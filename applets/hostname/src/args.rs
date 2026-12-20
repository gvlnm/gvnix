use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), all of hostname 3.23's own options (its `getopt_long`
// string is `aAdfbF:h?iIsVy`; measured with `cargo xtask gnu-run hostname -- …`):
//   (none) — the name
//   -s, --short — up to the first dot
//   -f, --fqdn, --long — canonical name from the resolver
//   -d, --domain — DNS domain name
//   -i, --ip-address — addresses of the name
//   -I, --all-ip-addresses — every interface address (trailing space, §7 pitfall 3)
//   -A, --all-fqdns —
//   -a, --alias — alias names (empty with modern resolvers)
//   -b, --boot — set the default name if none is available
//   -F, --file FILE — read the name from FILE (setting is out of scope, §3)
//   -y, --nis, --yp — NIS/YP domain (out of scope, §3: `NIS is not supported`)
//   -V, --version — the core's version text (stdout, exit 0; 08 §2, api-0.137)
//   -h, --help — the usage text (stdout, exit 255: `usage()` ends in `exit(-1)`)
//
// `-n`/`-x` are invalid options for the reference too (`invalid option -- 'n'`); the
// operand positional takes hyphen values, so the table is lenient and the core's getopt
// model stays out of the way: `scan()` below is the reference's `getopt_long` loop and
// carries its faults out for `run()` to print (`USAGE_EXIT = 255`, as for `ss`).

/// What `-h`/`--help` and `-V`/`--version` ask for. glibc prints the text inside the
/// option loop and exits (`usage()`'s `exit(-1)`; `-V`'s `return 0`), so the first of the
/// two wins over everything after it — an operand error, another flag — and `run()`
/// prints, keeping the reference's exit codes (255 for the usage, 0 for the version).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What to show when no name is being set (§5's table is only about `-f -d -i -A`
/// resolving, the `Type` itself follows hostname 3.23's `enum type_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Default,
    Short,
    Dns,
    Fqdn,
    Alias,
    Ip,
    AllFqdns,
    AllIps,
    /// `-y`: out of scope (§3), `hostname: NIS is not supported`, exit 1.
    Nis,
}

#[derive(Clone, Debug)]
pub struct HostnameArgs {
    /// `-h`/`--help` or `-V`/`--version`, first wins (glibc exits inside the loop).
    pub display: Option<Display>,
    /// The last type option read, as glibc's option loop leaves `type`.
    pub kind: Type,
    /// `-b`: the name may be read from a missing file at boot.
    pub boot: bool,
    /// The last `-F FILE` read (getopt overwrites, so the last wins).
    pub file: Option<OsString>,
    /// Whether that file exists (`ParseCtx::exists`, the `lstat` reading `rm` uses for
    /// its usage hint): `run()` may not touch the file system outside the stage's doors.
    pub file_exists: bool,
    /// Every non-option argument. The reference takes the first as the name to set and
    /// complains about any second (`usage(stderr)`, exit 255).
    pub operands: Vec<OsString>,
    /// The first fault glibc's `getopt_long` reports (its message without the
    /// `hostname: ` prefix), when one comes before any `-h`/`-V`. `run()` prints it to
    /// stderr, the usage text to stdout and exits 255 (`case '?': usage(stdout)`,
    /// hostname.c:503-505).
    pub fault: Option<String>,
}

// upstream: src/uu/hostname/src/hostname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`): upstream's clap has `--long`/`--fqdn` on one arg and `-y` only on `--nis`;
// hostname 3.23's `getopt_long` table has both long spellings and `-y` on `--nis` and
// `--yp` (hostname.c:449-466), so each is declared here. The reference wins on the
// differences (UPSTREAM.md).
mod options {
    pub const OPERAND: &str = "operand";
    pub const ALIAS: &str = "alias";
    pub const ALL_FQDNS: &str = "all-fqdns";
    pub const ALL_IPS: &str = "all-ip-addresses";
    pub const BOOT: &str = "boot";
    pub const DOMAIN: &str = "domain";
    pub const FILE: &str = "file";
    pub const FQDN: &str = "fqdn";
    pub const HELP: &str = "help";
    pub const IP: &str = "ip-address";
    pub const LONG: &str = "long";
    pub const NIS: &str = "nis";
    pub const SHORT: &str = "short";
    pub const VERSION: &str = "version";
    pub const YP: &str = "yp";
}

pub fn command() -> clap::Command {
    use options::*;
    // The operand takes hyphen values, so the table is *lenient* (getopt.rs: the core's
    // getopt model stays out of the way) and clap must accept everything the reference's
    // `getopt_long` accepts, leaving the rest to `scan()`:
    // - `infer_long_args` (04 §8) keeps unambiguous abbreviations working in the table
    //   itself (`--do` is `--domain`), as `getopt_long` does;
    // - `ignore_errors` swallows the faults the reference's `getopt_long` would report —
    //   an ambiguous abbreviation (`--fi`), `--fqdn=x`, an unknown option — so they all
    //   reach `scan()`, which answers with glibc's own wording, not clap's;
    // - every flag takes an optional value, so `--fqdn=x` and `--help=x` parse here and
    //   `scan()` reports `doesn't allow an argument` (glibc's wording);
    // - `-F`/`--file` take an optional value, so a bare `--file` parses here and
    //   `scan()` reports `requires an argument`.
    // `scan()` walks the raw arguments and answers for all of it; the matches below only
    // keep the table honest.
    let mut cmd = clap::Command::new("hostname")
        .about("Print the host name.")
        .override_usage(USAGE)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .ignore_errors(true)
        .arg(
            Arg::new(OPERAND)
                .hide(true)
                .num_args(0..)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(FILE)
                .short('F')
                .long(FILE)
                .value_name("file")
                .num_args(0..=1)
                .value_parser(value_parser!(OsString))
                .action(ArgAction::Set),
        );
    // The type/display flags, each also accepting an inline value (`--fqdn=x`), so the
    // reference's `getopt_long` fault wording — not clap's — answers for it.
    for (id, short) in [
        (ALIAS, Some('a')),
        (ALL_FQDNS, Some('A')),
        (DOMAIN, Some('d')),
        (BOOT, Some('b')),
        (FQDN, Some('f')),
        (HELP, Some('h')),
        (IP, Some('i')),
        (ALL_IPS, Some('I')),
        (LONG, None),
        (SHORT, Some('s')),
        (VERSION, Some('V')),
        (NIS, Some('y')),
        (YP, None),
    ] {
        let a = Arg::new(id)
            .num_args(0..=1)
            .value_parser(value_parser!(OsString))
            .action(ArgAction::Set);
        let a = match short {
            Some(c) => a.short(c),
            None => a,
        };
        cmd = cmd.arg(a.long(id));
    }
    cmd
}

/// The text `-h` prints on stdout before exiting 255: hostname 3.23's own `usage()`
/// (hostname.c:145-181), byte for byte as `cargo xtask gnu-run hostname -- -h` shows it.
/// `-V` prints the core's version text ([`version_text`], §7 pitfall 4).
pub const USAGE: &str = concat!(
    "Usage: hostname [-b] {hostname|-F file}         set host name (from file)\n",
    "       hostname [-a|-A|-d|-f|-i|-I|-s|-y]       display formatted name\n",
    "       hostname                                 display host name\n",
    "\n",
    "       {yp,nis,}domainname {nisdomain|-F file}  set NIS domain name (from file)\n",
    "       {yp,nis,}domainname                      display NIS domain name\n",
    "\n",
    "       dnsdomainname                            display dns domain name\n",
    "\n",
    "       hostname -V|--version|-h|--help          print info and exit\n",
    "\n",
    "Program name:\n",
    "       {yp,nis,}domainname=hostname -y\n",
    "       dnsdomainname=hostname -d\n",
    "\n",
    "Program options:\n",
    "    -a, --alias            alias names\n",
    "    -A, --all-fqdns        all long host names (FQDNs)\n",
    "    -b, --boot             set default hostname if none available\n",
    "    -d, --domain           DNS domain name\n",
    "    -f, --fqdn, --long     long host name (FQDN)\n",
    "    -F, --file             read host name or NIS domain name from given file\n",
    "    -i, --ip-address       addresses for the host name\n",
    "    -I, --all-ip-addresses all addresses for the host\n",
    "    -s, --short            short host name\n",
    "    -y, --yp, --nis        NIS/YP domain name\n",
    "\n",
    "Description:\n",
    "   This command can get or set the host name or the NIS domain name. You can\n",
    "   also get the DNS domain or the FQDN (fully qualified domain name).\n",
    "   Unless you are using bind or NIS for host lookups you can change the\n",
    "   FQDN (Fully Qualified Domain Name) and the DNS domain name (which is\n",
    "   part of the FQDN) in the /etc/hosts file.\n"
);

/// The text `-V`/`--version` prints (stdout, exit 0): the core's, in the reference's terms
/// (`hostname 3.23 (gvnix, hostname compatible)` first; 08 §2, api-0.137, owner 2026-12-08).
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Hostname as gvnix_applet_api::AppletImpl>::META)
}

/// hostname 3.23's `getopt_long` loop over the raw arguments (hostname.c:437-508): the
/// last type option wins, `-h`/`--help` and `-V`/`--version` end the loop, the operands
/// are the non-option arguments (glibc permutes them and keeps reading the options after
/// them), and the first fault glibc reports is carried out for `run()` to print.
///
/// Every fault ends the loop the way `case '?': usage(stdout)` does: `hostname:
/// <message>` on stderr, the usage text on stdout, exit 255 (hostname.c:503-505). The
/// messages are glibc 2.39's wording, measured against the reference
/// (`cargo xtask gnu-run hostname -- -x` and friends).
fn scan(
    c: &ParseCtx,
) -> (
    Option<Display>,
    Type,
    bool,
    Option<OsString>,
    Option<String>,
    Vec<OsString>,
) {
    /// hostname.c:438-453's `long_options` table, in its order: the ambiguity message
    /// lists the possibilities in it (`--all` → `'--all-fqdns' '--all-ip-addresses'`).
    const LONGS: &[(&str, char)] = &[
        ("domain", 'd'),
        ("boot", 'b'),
        ("file", 'F'),
        ("fqdn", 'f'),
        ("all-fqdns", 'A'),
        ("help", 'h'),
        ("long", 'f'),
        ("short", 's'),
        ("version", 'V'),
        ("alias", 'a'),
        ("ip-address", 'i'),
        ("all-ip-addresses", 'I'),
        ("nis", 'y'),
        ("yp", 'y'),
    ];
    let mut display = None;
    let mut kind = Type::Default;
    let mut boot = false;
    let mut file = None;
    let mut operands: Vec<OsString> = Vec::new();
    let mut i = 0;
    while i < c.args.len() {
        let a = c.args[i].to_string_lossy(); // lint: allow(lossy) option names are ASCII
        i += 1;
        if a == "--" {
            // everything after `--` is an operand, options and all (glibc's permuting
            // scan stops here; `hostname -- -x` sets `-x`, measured).
            operands.extend(c.args[i..].iter().cloned());
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            // glibc looks the name up as typed; an abbreviation must be unambiguous.
            let hits: Vec<(&str, char)> = LONGS
                .iter()
                .filter(|(n, _)| n.starts_with(name))
                .copied()
                .collect();
            let ch = match hits.as_slice() {
                [] => {
                    return (
                        display,
                        kind,
                        boot,
                        file,
                        Some(format!("unrecognized option '--{long}'")),
                        operands,
                    );
                }
                [one] => one.1,
                many => {
                    let possibilities: Vec<String> =
                        many.iter().map(|(n, _)| format!("'--{n}'")).collect();
                    return (
                        display,
                        kind,
                        boot,
                        file,
                        Some(format!(
                            "option '--{name}' is ambiguous; possibilities: {}",
                            possibilities.join(" ")
                        )),
                        operands,
                    );
                }
            };
            // glibc prints the *matched* name in `doesn't allow an argument` and
            // `requires an argument` (measured: `--fi` → `option '--file' requires an
            // argument`), and the whole typed argument in `unrecognized option`.
            let matched = hits
                .iter()
                .find(|(n, _)| n.starts_with(name))
                .map(|(n, _)| *n)
                .unwrap_or(name);
            if inline.is_some() && ch != 'F' {
                return (
                    display,
                    kind,
                    boot,
                    file,
                    Some(format!("option '--{matched}' doesn't allow an argument")),
                    operands,
                );
            }
            match ch {
                'd' => kind = Type::Dns,
                'a' => kind = Type::Alias,
                'f' => kind = Type::Fqdn,
                'A' => kind = Type::AllFqdns,
                'i' => kind = Type::Ip,
                'I' => kind = Type::AllIps,
                's' => kind = Type::Short,
                'y' => kind = Type::Nis,
                'b' => boot = true,
                'h' => {
                    display.get_or_insert(Display::Help);
                    return (display, kind, boot, file, None, operands);
                }
                'V' => {
                    display.get_or_insert(Display::Version);
                    return (display, kind, boot, file, None, operands);
                }
                'F' => {
                    file = Some(match inline {
                        Some(v) => OsString::from(v),
                        None => match c.args.get(i) {
                            Some(v) => v.clone(),
                            None => {
                                return (
                                    display,
                                    kind,
                                    boot,
                                    file,
                                    Some(format!("option '--{matched}' requires an argument")),
                                    operands,
                                );
                            }
                        },
                    });
                    if inline.is_none() {
                        i += 1;
                    }
                }
                // `matched` comes from LONGS, whose first characters are exactly the
                // arms above; the empty arm stands in for the impossible one (04 §7).
                _ => {}
            }
            continue;
        }
        let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
            // an operand: glibc's scan permutes it and keeps reading the options after
            // it (`hostname newname -F file` still sets `file`), so collect it and go on.
            operands.push(c.args[i - 1].clone());
            continue;
        };
        let chars: Vec<char> = cluster.chars().collect();
        let mut k = 0;
        while k < chars.len() {
            let ch = chars[k];
            match ch {
                'a' => kind = Type::Alias,
                'A' => kind = Type::AllFqdns,
                'd' => kind = Type::Dns,
                'f' => kind = Type::Fqdn,
                'i' => kind = Type::Ip,
                'I' => kind = Type::AllIps,
                's' => kind = Type::Short,
                'y' => kind = Type::Nis,
                'b' => boot = true,
                'h' => {
                    display.get_or_insert(Display::Help);
                    return (display, kind, boot, file, None, operands);
                }
                'V' => {
                    display.get_or_insert(Display::Version);
                    return (display, kind, boot, file, None, operands);
                }
                'F' => {
                    let rest: String = chars[k + 1..].iter().collect();
                    if rest.is_empty() {
                        match c.args.get(i) {
                            Some(v) => {
                                file = Some(v.clone());
                                i += 1;
                            }
                            None => {
                                return (
                                    display,
                                    kind,
                                    boot,
                                    file,
                                    Some("option requires an argument -- 'F'".into()),
                                    operands,
                                );
                            }
                        }
                    } else {
                        file = Some(OsString::from(rest));
                    }
                    break; // the value is the rest of the cluster; the loop ends
                }
                _ => {
                    return (
                        display,
                        kind,
                        boot,
                        file,
                        Some(format!("invalid option -- '{ch}'")),
                        operands,
                    );
                }
            }
            k += 1;
        }
    }
    (display, kind, boot, file, None, operands)
}

pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<HostnameArgs, UsageError> {
    // The operand positional takes hyphen values, so the table is lenient and clap's
    // matches say nothing the raw walk in `scan()` does not: glibc's getopt permutes the
    // arguments and reads the options after the operands, so `scan()` computes the
    // operands itself, the same way the reference's own loop does.
    let (display, kind, boot, file, fault, operands) = scan(c);
    // The two `usage(stderr)` paths (`hostname newname -F file`, `hostname newname
    // extra`) depend on whether the file reads at all, so `run()` decides them
    // (hostname.c:510-534: `read_file` first, then the clash checks).
    let file_exists = file.as_deref().is_some_and(|f| {
        // `fopen("")` fails with ENOENT; `ParseCtx::exists` would join the empty path
        // onto the cwd and answer for the directory.
        !f.is_empty() && c.exists(Path::new(f))
    });
    Ok(HostnameArgs {
        display,
        kind,
        boot,
        file,
        file_exists,
        operands,
        fault,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<HostnameArgs, UsageError> {
        let mut v = vec![OsString::from("hostname")];
        v.extend(args.iter().map(OsString::from));
        let m = command().try_get_matches_from(v.clone()).expect("valid");
        let c = ParseCtx {
            args: v[1..].to_vec(),
            ..ParseCtx::default()
        };
        parse(&m, &c)
    }

    fn ok(args: &[&str]) -> HostnameArgs {
        parse_args(args).expect("parse")
    }

    #[test]
    fn no_options_is_the_default_type() {
        let a = ok(&[]);
        assert_eq!(a.kind, Type::Default);
        assert_eq!(a.display, None);
        assert!(!a.boot);
        assert!(a.file.is_none());
        assert!(a.operands.is_empty());
    }

    #[test]
    fn the_last_type_option_wins() {
        // measured: `hostname -f -s` and `hostname -fs` print the short name
        assert_eq!(ok(&["-f", "-s"]).kind, Type::Short);
        assert_eq!(ok(&["-fs"]).kind, Type::Short);
        assert_eq!(ok(&["-s", "-f"]).kind, Type::Fqdn);
        assert_eq!(ok(&["-fd"]).kind, Type::Dns);
        assert_eq!(ok(&["--fqdn", "--short"]).kind, Type::Short);
        assert_eq!(ok(&["--long"]).kind, Type::Fqdn);
        assert_eq!(ok(&["-y"]).kind, Type::Nis);
        assert_eq!(ok(&["--yp"]).kind, Type::Nis);
        assert_eq!(ok(&["--nis"]).kind, Type::Nis);
        assert_eq!(ok(&["--all-ip-addresses"]).kind, Type::AllIps);
        assert_eq!(ok(&["--all-fqdns"]).kind, Type::AllFqdns);
        assert_eq!(ok(&["-a"]).kind, Type::Alias);
        assert_eq!(ok(&["-i"]).kind, Type::Ip);
    }

    #[test]
    fn display_is_the_first_help_or_version() {
        assert_eq!(ok(&["-h"]).display, Some(Display::Help));
        assert_eq!(ok(&["--help"]).display, Some(Display::Help));
        assert_eq!(ok(&["-V"]).display, Some(Display::Version));
        // glibc exits inside the option loop: the first wins
        assert_eq!(ok(&["-V", "-h"]).display, Some(Display::Version));
        assert_eq!(ok(&["-h", "-V"]).display, Some(Display::Help));
        assert_eq!(ok(&["-s", "-h", "-f"]).display, Some(Display::Help));
    }

    #[test]
    fn file_takes_a_value_and_the_last_wins() {
        assert_eq!(ok(&["-F", "a"]).file.as_deref(), Some(OsStr::new("a")));
        assert_eq!(
            ok(&["-Fa"]).file.as_deref(),
            Some(OsStr::new("a")),
            "the rest of the cluster is the value"
        );
        assert_eq!(ok(&["-bF", "a"]).file.as_deref(), Some(OsStr::new("a")));
        assert_eq!(ok(&["--file", "a"]).file.as_deref(), Some(OsStr::new("a")));
        assert_eq!(
            ok(&["--file=a", "-F", "b"]).file.as_deref(),
            Some(OsStr::new("b"))
        );
        assert!(ok(&["-b"]).boot);
        assert!(ok(&["--boot"]).boot);
    }

    #[test]
    fn operands_are_the_non_options() {
        assert_eq!(ok(&["newname"]).operands, vec![OsString::from("newname")]);
        assert_eq!(ok(&["-s", "a"]).operands, vec![OsString::from("a")]);
        // `-` alone is an operand, as for getopt
        assert_eq!(ok(&["-"]).operands, vec![OsString::from("-")],);
        // and after `--` too; parse keeps them all, `run()` makes the second one the
        // usage error (hostname.c:530-533)
        assert_eq!(ok(&["--", "-"]).operands, vec![OsString::from("-")],);
        assert_eq!(
            ok(&["-s", "a", "--", "b"]).operands,
            vec![OsString::from("a"), OsString::from("b")]
        );
    }

    #[test]
    fn the_first_getopt_fault_is_carried_out() {
        // glibc 2.39's wording, measured against the reference; every one of them ends
        // in `case '?': usage(stdout)` — stderr message, usage on stdout, exit 255.
        let cases = [
            (vec!["-x"], "invalid option -- 'x'"),
            (vec!["-s", "-x"], "invalid option -- 'x'"),
            (vec!["-F"], "option requires an argument -- 'F'"),
            (vec!["-sF"], "option requires an argument -- 'F'"),
            (vec!["--file"], "option '--file' requires an argument"),
            (
                vec!["--fqdn=x"],
                "option '--fqdn' doesn't allow an argument",
            ),
            (
                vec!["--help=x"],
                "option '--help' doesn't allow an argument",
            ),
            (vec!["--bogus"], "unrecognized option '--bogus'"),
            (vec!["--bogus=x"], "unrecognized option '--bogus=x'"),
            (
                vec!["--all"],
                "option '--all' is ambiguous; possibilities: '--all-fqdns' '--all-ip-addresses'",
            ),
            (vec!["--fi"], "option '--file' requires an argument"),
            (
                vec!["--f"],
                "option '--f' is ambiguous; possibilities: '--file' '--fqdn'",
            ),
        ];
        for (args, want) in cases {
            assert_eq!(ok(&args).fault.as_deref(), Some(want), "{args:?}");
        }
    }

    #[test]
    fn a_fault_before_help_wins_and_help_after_it_never_arrives() {
        // glibc exits inside the loop: `-x --help` faults at `-x`; `--help -x` prints
        // the help (the loop ended at `--help`).
        assert!(ok(&["-x", "--help"]).fault.is_some());
        assert_eq!(ok(&["--help", "-x"]).display, Some(Display::Help));
        assert_eq!(ok(&["--help", "-x"]).fault, None);
        // an unambiguous abbreviation is no fault: `--do` is `--domain`
        assert_eq!(ok(&["--do"]).fault, None);
        assert_eq!(ok(&["--do"]).kind, Type::Dns);
        // and `--` ends the scan: what follows is an operand, not an option
        assert_eq!(ok(&["--", "-x"]).fault, None);
        assert_eq!(ok(&["--", "-x"]).operands, vec![OsString::from("-x")]);
    }

    #[test]
    fn a_fault_prints_the_message_and_the_usage() {
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["-x"], b"");
        assert_eq!(out.code, 255);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: invalid option -- 'x'\n"
        );
        assert_eq!(out.stdout.as_slice(), USAGE.as_bytes());
    }

    #[test]
    fn a_second_operand_is_the_usage_text() {
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["a", "b"], b"");
        assert_eq!(out.code, 255);
        assert_eq!(out.stderr.as_slice(), USAGE.as_bytes());
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn a_name_with_a_missing_file_is_not_the_usage_text() {
        // the file reads first (hostname.c:511-514): ENOENT, not the clash
        let a = ok(&["newname", "-F", "f"]);
        assert_eq!(a.file.as_deref(), Some(OsStr::new("f")));
        assert!(!a.file_exists);
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["newname", "-F", "f"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hostname: No such file or directory\n"
        );
    }

    #[test]
    fn a_name_with_an_existing_file_is_the_usage_text() {
        let dir = std::env::var("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        let f = dir
            .join("gvnix-hostname-file-test")
            .to_str()
            .unwrap()
            .to_string();
        let _ = std::fs::write(&f, b"x\n");
        let out = gvnix_applet_api::testing::run::<crate::Hostname>(&["newname", "-F", &f], b"");
        assert_eq!(out.code, 255);
        assert_eq!(out.stderr.as_slice(), USAGE.as_bytes());
        assert!(out.stdout.is_empty());
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn usage_is_the_reference_text() {
        // hostname 3.23's usage(), one `\n` per line, 33 lines, ending with the /etc/hosts
        // sentence (hostname.c:145-181, captured from `gnu-run hostname -- -h`).
        assert!(USAGE.starts_with("Usage: hostname [-b] {hostname|-F file}"));
        assert!(USAGE.ends_with("part of the FQDN) in the /etc/hosts file.\n"));
        assert_eq!(USAGE.lines().count(), 33);
    }

    #[test]
    fn abbreviations_of_the_type_longs() {
        // GNU's getopt_long takes an unambiguous abbreviation
        assert_eq!(ok(&["--dom"]).kind, Type::Dns);
        assert_eq!(ok(&["--ip"]).kind, Type::Ip);
        assert_eq!(ok(&["--sh"]).kind, Type::Short);
    }
}
