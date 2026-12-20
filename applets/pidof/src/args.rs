//! Parsing: sysvinit-utils 3.08 `pidof`'s option loop and the checks around it.
//!
//! The reference is `main_pidof` in `src/killall5.c` of sysvinit 3.08, the file Ubuntu's
//! `/usr/bin/pidof` is a hard link of (both `/usr/bin/pidof` and `/sbin/killall5`, same
//! md5sum, `sysvinit-utils 3.08-6ubuntu3`). Its option loop is glibc `getopt` with
//! `opterr = 0` and the optstring `"qhco:d:sxzn"` (killall5.c:953-1012), so:
//!
//! - there are **no long options at all**. `--help`, `--version` and every other `--word` land
//!   in `default:`, which is `nsyslog(LOG_ERR, "invalid options on command line!\n");
//!   exit(1);` (killall5.c:999-1002). `-V`, `-b` and any other letter the optstring lacks take
//!   that path too (docs/applets/pidof.md §3).
//! - an unknown option exits *there*, so nothing later on the command line is read and no
//!   process is looked at.
//! - `-h` prints killall5's `pidof_usage` and exits 0 *inside the loop* (killall5.c:963-965).
//! - `optind` is never used to skip the operands, so glibc's permutation lets an option follow
//!   an operand: `pidof sleep -s` does take `-s`.
//! - `-c` sets `chroot_check` (killall5.c:976-978), which in Ubuntu's build means "same root
//!   directory" (killall5.c:1013-1027: `chroot()` when euid 0, a plain flag otherwise).
//!   docs/applets/pidof.md §3 puts it out of scope, so [`parse`] refuses it — see `-c` below.
//!
//! [`parse`] walks the words itself instead of reading [`ArgMatches`] values, because the plan
//! needs what killall5 needs in order: the value of *every* `-o` occurrence and its tokens
//! (killall5.c:982-998), the first **byte** of `-d`'s value (killall5.c:979-981), the place of
//! a bare `--` (glibc stops option processing there, so `pidof -- -q` hunts for a program
//! called `-q`), and the byte-exact operands that [`crate::matcher`] compares against
//! `/proc`. [`command`] still declares everything, because the core checks the command line
//! against it the way glibc `getopt_long` would (04 §2) and that check is what sets
//! [`ParseCtx::options_cut`].

use std::ffi::{OsStr, OsString};

use gvnix_applet_api::prelude::*;

/// killall5's `pidof_usage` (killall5.c:889-905), byte for byte: one space before each
/// option, and the blank line the last `fprintf`'s own `"\n"` leaves behind. `-c` is in it
/// because killall5 lists it, though gvnix refuses the flag.
pub const USAGE: &str = concat!(
    "pidof usage: [options] <program-name>\n",
    "\n",
    " -c           Return PIDs with the same root directory\n",
    " -d <sep>     Use the provided character as output separator\n",
    " -h           Display this help text\n",
    " -n           Avoid using stat system function on network shares\n",
    " -o <pid>     Omit results with a given PID\n",
    " -q           Quiet mode. Do not display output\n",
    " -s           Only return one PID\n",
    " -x           Return PIDs of shells running scripts with a matching name\n",
    " -z           List zombie and I/O waiting processes. May cause pidof to hang.\n",
    "\n",
);

/// What killall5's option loop prints and then exits 0 for. `-h` is the only one killall5
/// has; `--help` is gvnix's own spelling of it, because every gvnix usage error ends with
/// "Try `<prog> --help`" and because `xtask gate`'s G11 reads `gvnix pidof --help` (04 §2).
/// killall5 itself treats `--help` as an invalid option; see NOTES.md for the difference, and
/// for what a bad option after `-h` does in each of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
}

/// One `-o` token, after killall5's `%PPID`/`atoi` handling (killall5.c:986-997).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Omit {
    /// A number of at least 1. killall5 keeps these in a `pid_t` array.
    Pid(u32),
    /// `%PPID`, whose number killall5 takes from `getppid()`; [`crate::run`] resolves it to
    /// the pid of the process that started this gvnix, which is the same parent (NOTES.md).
    Parent,
}

/// The parsed command line (08 §3: the type is `Debug`, for the core's `--explain`).
#[derive(Clone, Debug)]
pub struct PidofArgs {
    /// `-h` or `--help`: [`USAGE`] on stdout, exit 0, before any other check.
    pub display: Option<Display>,
    /// `-s` (`PIDOF_SINGLE`): only the first pid of each operand.
    pub single: bool,
    /// `-x` (`scripts_too`): also match shells running a script with a matching name.
    pub scripts: bool,
    /// `-q` (`PIDOF_QUIET`): print nothing, but the exit status still says "found".
    pub quiet: bool,
    /// `-z`: do not skip zombies. killall5 skips them while it reads `/proc` (killall5.c:596).
    pub zombies: bool,
    /// `-n` (`PIDOF_NETFS`): accepted, changes nothing. See NOTES.md.
    pub netfs: bool,
    /// The first option the spec card §3 puts out of scope (`-c`, `-m`), recorded where
    /// killall5's loop would have read it, so that its order against a later bad option is
    /// kept and [`parse`] can refuse it. `-c` is a real killall5 flag (`chroot_check`,
    /// killall5.c:976-978); `-m` is one killall5 has never had, and the card names it because
    /// `killall5 -m` is what the same binary does when run under the other name
    /// (killall5.c:1160) and a user may well try it here.
    pub out_of_scope: Option<char>,
    /// `-d SEP`: the separator byte between pids. killall5 assigns `optarg[0]`, so `-d ",;"`
    /// separates with `,` and `-d ''` separates with a NUL byte (measured, NOTES.md).
    pub separator: u8,
    /// Every `-o` token, in command-line order. The list is global, not per operand
    /// (killall5.c:1144).
    pub omit: Vec<Omit>,
    /// The `PROGRAM…` operands, as bytes: killall5 compares them against `/proc` verbatim, so
    /// a non-UTF-8 operand is a matchable name, not a rejection.
    pub programs: Vec<OsString>,
    /// What killall5's `nsyslog` would have put on stderr. It writes to stderr only when stdin
    /// is a terminal (killall5.c:909-932, `ttyname(0)`), so these are collected only for a
    /// terminal; [`crate::run`] writes them before anything else.
    pub messages: Vec<Vec<u8>>,
}

impl Default for PidofArgs {
    fn default() -> Self {
        Self::new()
    }
}

impl PidofArgs {
    pub fn new() -> Self {
        PidofArgs {
            display: None,
            single: false,
            scripts: false,
            quiet: false,
            zombies: false,
            netfs: false,
            out_of_scope: None,
            // killall5 starts with `sep = ' '` (killall5.c:944) and prints it after every pid
            // but the last, then one `"\n"`.
            separator: b' ',
            omit: Vec::new(),
            programs: Vec::new(),
            messages: Vec::new(),
        }
    }

    /// True when an operand starts with `/`: killall5 resolves those with `realpath`
    /// (killall5.c:733-737) and compares them against each process's executable, which is the
    /// one field [`crate::run`] has to ask the process table for extra.
    pub fn wants_exe(&self) -> bool {
        self.programs
            .iter()
            .any(|p| OsStr::as_encoded_bytes(p).first() == Some(&b'/'))
    }
}

/// The option table, in killall5's optstring order. No id is `help` or `version`: those two ids
/// tell the core "this option ends option processing, glibc-style" (04 §2), and killall5 has no
/// such option — its `-h` is an ordinary switch that happens to exit. Keeping them un-endings is
/// what lets [`parse`] answer any core option cut as killall5's `'?'` case; the cost is that a bad
/// option *after* `-h` prints the core's getopt text, where killall5's loop never reads it at all
/// (`NOTES.md`, and `CONTRACT_REQUEST.md` for the way to say "`opterr = 0`" that would let both
/// spellings of the help option be one argument named `help`).
pub fn command() -> Command {
    Command::new("pidof")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // 04 §8 asks for this on every applet; killall5 has no long option to infer, and
        // [`walk`] answers each `--word` it is handed with the same invalid-options exit the
        // core's own glibc check gives one it cannot resolve, so inference moves only *where*
        // a long word is refused, never what the run prints or returns.
        .infer_long_args(true)
        // a repeated option keeps its last value, as assigning the same variable does.
        .args_override_self(true)
        .arg(
            Arg::new("h")
                .short('h')
                .action(ArgAction::SetTrue)
                .help("Display this help text"),
        )
        // gvnix's spelling of `-h`; see [`Display`]. Not named `help`, and see [`command`].
        .arg(
            Arg::new("help_long")
                .long("help")
                .action(ArgAction::SetTrue)
                .help("Display this help text"),
        )
        .arg(
            Arg::new("single")
                .short('s')
                .action(ArgAction::SetTrue)
                .help("Only return one PID"),
        )
        .arg(
            Arg::new("scripts")
                .short('x')
                .action(ArgAction::SetTrue)
                .help("Return PIDs of shells running scripts with a matching name"),
        )
        .arg(
            Arg::new("omit")
                .short('o')
                .action(ArgAction::Append)
                .value_name("PID")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("Omit results with a given PID"),
        )
        .arg(
            Arg::new("delim")
                .short('d')
                .action(ArgAction::Append)
                .value_name("SEP")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("Use the provided character as output separator"),
        )
        .arg(
            Arg::new("quiet")
                .short('q')
                .action(ArgAction::SetTrue)
                .help("Quiet mode. Do not display output"),
        )
        .arg(
            Arg::new("netfs")
                .short('n')
                .action(ArgAction::SetTrue)
                .help("Avoid using stat system function on network shares"),
        )
        .arg(
            Arg::new("zombies")
                .short('z')
                .action(ArgAction::SetTrue)
                .help("List zombie and I/O waiting processes. May cause pidof to hang."),
        )
        // Declared so the core's option check does not cut on them: the spec card (§3) wants
        // these two refused as out of scope, which is the applet's message, not getopt's.
        .arg(
            Arg::new("root_check")
                .short('c')
                .action(ArgAction::SetTrue)
                .help("Return PIDs with the same root directory (not supported by gvnix yet)"),
        )
        .arg(
            Arg::new("no_parent")
                .short('m')
                .action(ArgAction::SetTrue)
                .help(
                    "killall5's own flag, for the processes in its leading pid group (not pidof's)",
                ),
        )
        .arg(
            Arg::new("program")
                .action(ArgAction::Append)
                .value_name("PROGRAM")
                .value_parser(value_parser!(OsString)),
        )
}

/// killall5.c:953-1012, and the two things it does after the loop.
pub fn parse(_m: &ArgMatches, c: &ParseCtx) -> Result<PidofArgs, UsageError> {
    let mut a = PidofArgs::new();
    walk(c, &mut a)?;
    // killall5 has exited its loop already for `-h` (`pidof_usage(); exit(0);`), so the
    // messages it printed on the way are all there is and nothing below is checked.
    if a.display.is_some() {
        return Ok(a);
    }
    // The core's own check stopped at the next word (api-0.80): an option killall5's optstring
    // does not have, or a `-d`/`-o` with nothing after it. glibc returns `'?'`, which is
    // killall5's invalid-options exit; without a terminal that exit is silent.
    if c.options_cut {
        return Err(invalid_options(&a, c.stdin_tty));
    }
    if let Some(ch) = a.out_of_scope {
        return Err(UsageError::unsupported(&format!("-{ch}")));
    }
    Ok(a)
}

/// killall5.c:999-1002: `nsyslog(LOG_ERR, "invalid options on command line!\n"); exit(1);`.
/// `nsyslog` writes to stderr only when stdin is a terminal (killall5.c:909-932) and it adds a
/// newline to a message that already ends in one — hence the reference's message plus a blank
/// line on a terminal, and nothing at all otherwise (the text went to syslog) with the same
/// status 1. Both are measured (docs/applets/pidof.md §7.1: "measure stderr").
///
/// The warnings `walk` collected on the way (an illegal `-o` value) come first, in the order
/// killall5's loop met them.
fn invalid_options(a: &PidofArgs, tty: bool) -> UsageError {
    if !tty {
        return UsageError::raw(String::new(), 1);
    }
    let mut text = Vec::new();
    for m in &a.messages {
        text.extend_from_slice(m);
    }
    text.extend_from_slice(b"pidof: invalid options on command line!\n\n");
    // A non-UTF-8 `-o` token can only be shown lossily here: `UsageError` carries a `String`.
    // The same message on the non-fatal path keeps its bytes (`run` writes them to `io.err()`).
    UsageError::raw(String::from_utf8_lossy(&text).into_owned(), 1) // lint: allow(lossy)
}

/// One `nsyslog` line as the reference wrote it, kept only where it wrote to stderr.
fn note(a: &mut PidofArgs, tty: bool, text: &[u8]) {
    if !tty {
        return;
    }
    let mut m = b"pidof: ".to_vec();
    m.extend_from_slice(text);
    m.extend_from_slice(b"\n\n");
    a.messages.push(m);
}

/// The option loop, over the words the core read (`ParseCtx::args`; on a cut, the words
/// before the one its check refused).
fn walk(c: &ParseCtx, a: &mut PidofArgs) -> Result<(), UsageError> {
    let words = &c.args;
    let tty = c.stdin_tty;
    // glibc's `--`: option processing stops there, so every later word is an operand
    // (`pidof -- -q` looks for a program called `-q`, and `-- -bash` is how a login shell is
    // named — docs/applets/pidof.md §7.2).
    let mut operands_only = false;
    let mut i = 0usize;
    while i < words.len() {
        let w = OsStr::as_encoded_bytes(&words[i]);
        if !operands_only && w == b"--" {
            operands_only = true;
            i += 1;
            continue;
        }
        if !operands_only && w.first() == Some(&b'-') && w.len() > 1 {
            if w[1] == b'-' {
                // A long option. killall5 has none — `--version` and friends are its
                // invalid-options exit — but gvnix spells `-h` as `--help` (see [`Display`]).
                if w == b"--help" {
                    a.display = Some(Display::Help);
                    return Ok(());
                }
                return Err(invalid_options(a, tty));
            }
            // A glibc cluster: `-sx` is `-s -x`, and `-d,` takes the rest of the word.
            let mut rest = &w[1..];
            while !rest.is_empty() {
                let ch = rest[0];
                rest = &rest[1..];
                let val: &[u8] = match ch {
                    b'd' | b'o' => {
                        if !rest.is_empty() {
                            let v = rest;
                            rest = b"";
                            v
                        } else if i + 1 < words.len() {
                            i += 1;
                            OsStr::as_encoded_bytes(&words[i])
                        } else {
                            // glibc's "option requires an argument" is `'?'` to killall5. The
                            // core normally cuts here, and [`parse`] answers that the same way.
                            return Err(invalid_options(a, tty));
                        }
                    }
                    _ => b"",
                };
                match ch {
                    b'h' => {
                        // killall5 prints the usage and exits inside the loop: whatever
                        // follows the `-h` is never read (`pidof -h sleep` is the usage).
                        a.display = Some(Display::Help);
                        return Ok(());
                    }
                    b's' => a.single = true,
                    b'x' => a.scripts = true,
                    b'q' => a.quiet = true,
                    b'z' => a.zombies = true,
                    b'n' => a.netfs = true,
                    b'c' | b'm' => {
                        // kept, and refused after the loop, unless something worse is met first.
                        if a.out_of_scope.is_none() {
                            a.out_of_scope = Some(ch as char);
                        }
                    }
                    b'd' => {
                        // `optarg[0]`, and `optarg` of an empty argument *is* the NUL byte:
                        // `-d ''` separates with 0, `-d ",;"` separates with `,`.
                        a.separator = val.first().copied().unwrap_or(0);
                    }
                    b'o' => omit(val, a, tty),
                    // killall5's `default:` — any option its optstring does not know. Only
                    // reachable for a word the core's check allowed, i.e. never today; it is
                    // here so that an unknown letter can never be taken for an operand.
                    _ => return Err(invalid_options(a, tty)),
                }
            }
            i += 1;
            continue;
        }
        a.programs.push(words[i].clone());
        i += 1;
    }
    Ok(())
}

/// killall5.c:982-998: `strsep(&here, ",;:")` splits one `-o` argument into tokens, so
/// separators next to each other yield empty tokens; `%PPID` becomes `getppid()`; every other
/// token goes through `atoi`, and a value below 1 — which is what anything unparsable gives —
/// is reported and dropped.
fn omit(val: &[u8], a: &mut PidofArgs, tty: bool) {
    for token in split_bytes(val, b",;:") {
        if token.first() == Some(&b'%') {
            // killall5.c:986 compares the whole token, so `%ppid` is not `%PPID`.
            if token != b"%PPID" {
                illegal_omit(token, a, tty);
                continue;
            }
            a.omit.push(Omit::Parent);
            continue;
        }
        let v = atoi(token);
        if v < 1 {
            illegal_omit(token, a, tty);
            continue;
        }
        a.omit.push(Omit::Pid(v as u32));
    }
}

/// killall5.c:991-995: `nsyslog(LOG_ERR, "illegal omit pid value (%s)!\n", token); continue;`
/// — a warning, not an error. The omit is dropped and the search goes on, so the exit status
/// and the other omits are unaffected (measured: `-o abc` still omits nothing and prints the
/// rest).
fn illegal_omit(token: &[u8], a: &mut PidofArgs, tty: bool) {
    let mut m = b"illegal omit pid value (".to_vec();
    m.extend_from_slice(token);
    m.extend_from_slice(b")!");
    note(a, tty, &m);
}

/// glibc `atoi`: leading white space, an optional sign, decimal digits, and 0 for anything
/// else — `strtol` stops at the first character it cannot use, and killall5's `opid < 1` test
/// turns that 0 into its warning. An out-of-range number saturates rather than wrapping.
fn atoi(b: &[u8]) -> i64 {
    let mut i = 0;
    // isspace(): the five white space characters, and the vertical tab and form feed.
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')) {
        i += 1;
    }
    let neg = match b.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut n: i64 = 0;
    let mut any = false;
    while let Some(c @ b'0'..=b'9') = b.get(i).copied() {
        any = true;
        n = n.saturating_mul(10).saturating_add(i64::from(c - b'0'));
        i += 1;
    }
    if !any {
        return 0;
    }
    if neg { -n } else { n }
}

/// `strsep(&here, ",;:")`: every separator ends a token, consecutive ones included.
fn split_bytes<'a>(b: &'a [u8], seps: &[u8]) -> Vec<&'a [u8]> {
    // one lifetime: the tokens come from `b`.
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in b.iter().enumerate() {
        if seps.contains(c) {
            out.push(&b[start..i]);
            start = i + 1;
        }
    }
    out.push(&b[start..]);
    out
}

/// What the core does for an applet with `OPTIONS_IN_ORDER` (api-0.80): its own glibc check
/// runs first, and when that fails at word *k* `parse()` is called on the words before *k*
/// with [`ParseCtx::options_cut`] set. The `Err` here is the message the applet asked for;
/// the core's getopt text is not rendered, because a non-deferred applet error replaces it.
/// `tty` stands in for `stdin_tty`, which decides whether killall5's `nsyslog` wrote to
/// stderr or to the system log.
#[cfg(test)]
pub(crate) fn parsed(w: &[&str], tty: bool) -> Result<PidofArgs, UsageError> {
    let cmd = command();
    let raw: Vec<OsString> = w.iter().map(OsString::from).collect();
    let (args, cut) = match gvnix_applet_api::getopt::OptTable::new(&cmd).check_at(&raw) {
        Ok(_) => (raw, false),
        Err((at, _)) => (raw[..at].to_vec(), true),
    };
    let m = cmd
        .try_get_matches_from(std::iter::once(OsString::from("pidof")).chain(args.iter().cloned()))
        .map_err(|e| UsageError::new(e.to_string()))?;
    let c = ParseCtx {
        prog: "pidof".into(),
        args,
        stdin_tty: tty,
        options_cut: cut,
        ..Default::default()
    };
    parse(&m, &c)
}

/// A run that parses, on a pipe.
#[cfg(test)]
pub(crate) fn parse_words(w: &[&str]) -> PidofArgs {
    parsed(w, false).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(w: &[&str]) -> PidofArgs {
        parsed(w, false).expect("parses")
    }

    fn err(w: &[&str]) -> UsageError {
        parsed(w, false).expect_err("a usage error")
    }

    /// `single scripts quiet zombies netfs separator omits operands`.
    fn shape(a: &PidofArgs) -> String {
        format!(
            "{} {} {} {} {} '{}' {:?} {:?}",
            a.single,
            a.scripts,
            a.quiet,
            a.zombies,
            a.netfs,
            a.separator as char,
            a.omit,
            a.programs
        )
    }

    #[test]
    fn flags_and_operands() {
        assert_eq!(
            shape(&ok(&["-s", "-x", "-q", "-z", "-n", "sleep"])),
            "true true true true true ' ' [] [\"sleep\"]"
        );
        // a cluster, and an option after an operand (glibc permutes; killall5 never sets
        // POSIXLY_CORRECT).
        assert_eq!(
            shape(&ok(&["sleep", "-sx"])),
            "true true false false false ' ' [] [\"sleep\"]"
        );
        // `-d` takes the first byte of its value, attached or separate.
        assert_eq!(
            shape(&ok(&["-d", ",;", "sleep"])),
            "false false false false false ',' [] [\"sleep\"]"
        );
        assert_eq!(
            shape(&ok(&["-d,", "sleep"])),
            "false false false false false ',' [] [\"sleep\"]"
        );
        assert_eq!(
            shape(&ok(&["-d", "", "sleep"])),
            "false false false false false '\0' [] [\"sleep\"]"
        );
        // the last `-d` wins, as overwriting `sep` does.
        assert_eq!(
            shape(&ok(&["-d", ",", "-d", ";", "sleep"])),
            "false false false false false ';' [] [\"sleep\"]"
        );
        // a bare `--` and the login-shell name it makes possible (§7.2).
        assert_eq!(
            shape(&ok(&["--", "-q"])),
            "false false false false false ' ' [] [\"-q\"]"
        );
        assert_eq!(
            shape(&ok(&["--", "-bash"])),
            "false false false false false ' ' [] [\"-bash\"]"
        );
        // as `-d`'s value, `--` is a value, not the separator marker (glibc takes the word).
        assert_eq!(
            shape(&ok(&["-d", "--", "sleep"])),
            "false false false false false '-' [] [\"sleep\"]"
        );
        // with no operand at all killall5 simply finds nothing: exit 1, no message.
        assert_eq!(shape(&ok(&[])), "false false false false false ' ' [] []");
        assert_eq!(
            shape(&ok(&["-s"])),
            "true false false false false ' ' [] []"
        );
    }

    #[test]
    fn omit_lists_are_split_on_three_separators() {
        let a = ok(&["-o", "5,6;7:8", "-o", "9", "sleep"]);
        assert_eq!(
            a.omit,
            vec![
                Omit::Pid(5),
                Omit::Pid(6),
                Omit::Pid(7),
                Omit::Pid(8),
                Omit::Pid(9)
            ]
        );
        assert_eq!(ok(&["-o", "%PPID", "sleep"]).omit, vec![Omit::Parent]);
        // `%ppid` and `x` are warnings that drop themselves, and `5` still omits.
        assert_eq!(ok(&["-o", "5,%ppid,x", "sleep"]).omit, vec![Omit::Pid(5)]);
        // consecutive separators are empty tokens, which `atoi` reads as 0.
        assert_eq!(
            ok(&["-o", "5,,6", "sleep"]).omit,
            vec![Omit::Pid(5), Omit::Pid(6)]
        );
        // a token `atoi` reads past its garbage is still that number.
        assert_eq!(ok(&["-o", "19abc", "sleep"]).omit, vec![Omit::Pid(19)]);
        assert_eq!(ok(&["-o", "-3", "sleep"]).omit, vec![]);
    }

    #[test]
    fn illegal_omits_are_terminal_messages_only() {
        let a = parsed(&["-o", "abc", "-o", "0", "sleep"], true).expect("parses");
        assert_eq!(
            a.messages,
            vec![
                b"pidof: illegal omit pid value (abc)!\n\n".to_vec(),
                b"pidof: illegal omit pid value (0)!\n\n".to_vec(),
            ]
        );
        // without a terminal the same run says nothing (killall5 logged to syslog instead).
        assert!(ok(&["-o", "abc", "-o", "0", "sleep"]).messages.is_empty());
    }

    #[test]
    fn atoi_is_libc_s() {
        assert_eq!(atoi(b"12"), 12);
        assert_eq!(atoi(b" 12abc"), 12);
        assert_eq!(atoi(b"-3"), -3);
        assert_eq!(atoi(b"+4"), 4);
        assert_eq!(atoi(b""), 0);
        assert_eq!(atoi(b"abc"), 0);
        assert_eq!(atoi(b"  "), 0);
        assert_eq!(atoi(b"99999999999999999999"), i64::MAX);
    }

    #[test]
    fn unknown_options_are_killall5_s_invalid_exit() {
        // Measured against sysvinit-utils 3.08-6ubuntu3: `-Q`, `-V`, `-b`, `--version`,
        // `--help` (killall5 has no long option) and a `-d` with nothing after it all exit 1,
        // with nothing on stdout and nothing on stderr without a terminal.
        // `--help` is not in this list: gvnix answers it with the usage text where killall5
        // would call it an invalid option, on purpose (see `help_is_a_display_…` and NOTES.md).
        for w in [
            vec!["-Q", "sleep"],
            vec!["--version", "sleep"],
            vec!["-V", "sleep"],
            vec!["-b", "sleep"],
            vec!["sleep", "-Q"],
            vec!["-d"],
            vec!["-o"],
        ] {
            let e = err(&w);
            assert_eq!(e.message, "", "{w:?}");
            assert_eq!(e.code, Some(1), "{w:?}");
            assert!(e.raw, "{w:?}");
        }
        // with a terminal, the same runs say why.
        let e = parsed(&["-Q", "sleep"], true).expect_err("a usage error");
        assert_eq!(e.message, "pidof: invalid options on command line!\n\n");
        // warnings met before the bad option are printed first, as the loop printed them.
        let e = parsed(&["-o", "x", "-Q"], true).expect_err("a usage error");
        assert_eq!(
            e.message,
            "pidof: illegal omit pid value (x)!\n\npidof: invalid options on command line!\n\n"
        );
    }

    #[test]
    fn help_is_a_display_and_short_circuits_the_rest() {
        for w in [
            vec!["-h"],
            vec!["--help"],
            vec!["-h", "sleep"],
            vec!["sleep", "-h"],
            // a bad option *before* the `-h` is read first, and killall5's `'?'` exits there.
            // One *after* it is the case the core's option check reads before we do, and answers
            // with its own getopt text instead of the usage: `tests/procdiff.yaml` leaves that
            // combination out and NOTES.md says so.
            vec!["sleep", "-h", "-c"],
        ] {
            assert_eq!(ok(&w).display, Some(Display::Help), "{w:?}");
        }
        // killall5 exits in its loop, so a `-c` or a bad option after the `-h` is never read.
        let a = ok(&["-h", "-c"]);
        assert_eq!(a.display, Some(Display::Help));
        assert_eq!(a.out_of_scope, None);
        assert_eq!(ok(&["-o", "x", "-h"]).display, Some(Display::Help));
        // `-c` and `-m` alone are the spec card's refusals (§3), messages of gvnix's own.
        for (w, flag) in [(["-c", "sleep"], "-c"), (["-m", "sleep"], "-m")] {
            let e = err(&w);
            assert_eq!(
                e.message,
                format!("option '{flag}' is not supported by gvnix yet")
            );
            // no code of its own: the core's USAGE_EXIT (1) is what the status becomes.
            assert_eq!(e.code, None);
        }
        // the first of the two is the one named.
        assert!(err(&["-m", "-c"]).message.contains("'-m'"));
        // a bad option *before* `-c` is killall5's exit, not the refusal.
        assert_eq!(err(&["-c", "-Q", "sleep"]).message, "");
    }

    #[test]
    fn operands_keep_their_bytes() {
        // a name with a space (setproctitle), a name that is not UTF-8, and an empty operand:
        // all are names, and killall5 compares them as bytes (`!*s` matches nothing).
        let a = ok(&["my worker", "\u{fffd}"]);
        assert_eq!(a.programs.len(), 2);
        assert!(ok(&[""]).programs[0].is_empty());
        assert!(ok(&["/usr/bin/sleep"]).wants_exe());
        assert!(!ok(&["sleep"]).wants_exe());
        // a path operand that is only relative is not a path for killall5 (`prog[0] != '/'`).
        assert!(!ok(&["bin/sleep"]).wants_exe());
    }
}
