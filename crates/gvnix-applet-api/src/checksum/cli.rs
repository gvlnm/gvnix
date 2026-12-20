// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The option definitions of the checksum family (api-0.110: moved here from `sha256sum`,
//! with `b2sum`'s and `cksum`'s options added), from upstream's `ChecksumCommand`
//! trait — the code `sha256sum`'s `uu_app()` runs (08 §1.1 approach 3: start `command()`
//! from upstream's `uu_app()`, keep the option names, adapt what collides with GNU or with
//! the reserved gvnix options).
//!
//! // upstream: vendor/uutils-coreutils/src/uu/checksum_common/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//!
//! What is verbatim and what is not, function by function (UPSTREAM.md "The CLI"):
//!
//! | upstream | here | change |
//! |---|---|---|
//! | `options` (`cli.rs:10-34`) | `options` | the ten names this utility has; the six `cksum`-only ones (`ALGORITHM`, `DEBUG`, `UNTAGGED`, `LENGTH`, `RAW`, `BASE64`) are left out because `sha256sum`'s `long_options` has no such entry (`src/digest.c:373-406`) |
//! | `with_check_and_opts` (`cli.rs:84-127`) | `check_and_opts` | `gvnix:` GNU's order, so an ambiguous abbreviation lists the candidates in glibc's order; GNU's help strings instead of `translate!`; `overrides_with_all` dropped, because GNU's option loop, not clap, decides which of `--status`/`-w`/`--quiet` is in effect (`src/digest.c:1410-1433`, applied by `parse()` in argv order) |
//! | `with_binary` / `with_text` (`cli.rs:128-149`) | `binary` / `text` | `gvnix:` visible, with GNU's help text — upstream hides both, and G11 asks for every in-scope option to be listed; `overrides_with(TEXT)` dropped, same reason as above |
//! | `with_tag` (`cli.rs:150-162`) | `tag` | `gvnix:` GNU's help string; `is_default` is always `false` here, which is what the standalone utilities pass (`lib.rs:132-140`) |
//! | `with_zero` (`cli.rs:195-201`) | `zero` | verbatim but for the help string |
//! | `default_checksum_app`'s `FILE` argument (`lib.rs:108-115`) | `files` | `gvnix:` no `default_value("-")` — `StageIo::open_operands` already reads the stage input when there is no operand, and the row's `file` field must say `-` for it, which a defaulted value would also do; kept as `Append` of `OsString` |

// 04 §1: clap and the byte types come from the API's prelude, so versions stay unified.
use crate::prelude::*;

/// List of all options that can be encountered in checksum utils.
///
/// The `cksum`-specific ones are dropped, as this utility has no such option; the
/// declaration order below is GNU's `long_options` order (`src/digest.c:373-406`), which
/// decides the wording of `sha256sum --s` ("possibilities: '--status' '--strict'").
pub mod options {
    // positional arg
    pub const FILE: &str = "file";

    pub const CHECK: &str = "check";
    pub const IGNORE_MISSING: &str = "ignore-missing";
    pub const QUIET: &str = "quiet";
    pub const STATUS: &str = "status";
    pub const WARN: &str = "warn";
    pub const STRICT: &str = "strict";
    pub const TAG: &str = "tag";
    pub const ZERO: &str = "zero";
    pub const TEXT: &str = "text";
    pub const BINARY: &str = "binary";
    // api-0.110: `b2sum`'s and `cksum`'s (upstream's `options`, `cli.rs:10-34`)
    pub const LENGTH: &str = "length";
    pub const ALGORITHM: &str = "algorithm";
    pub const BASE64: &str = "base64";
    pub const DEBUG: &str = "debug";
    pub const RAW: &str = "raw";
    pub const UNTAGGED: &str = "untagged";
}

/// `-l, --length=BITS` (`b2sum`, `cksum`): a value, checked by `parse` with GNU's words.
pub fn length() -> Arg {
    Arg::new(options::LENGTH)
        .short('l')
        .long(options::LENGTH)
        .action(ArgAction::Set)
        .value_parser(value_parser!(OsString))
        .value_name("BITS")
        .help("digest length in bits; must not exceed the max for\n                          the blake2 algorithm and must be a multiple of 8")
}

/// `-a, --algorithm=TYPE` (`cksum`): a value, checked by `parse` (argmatch's words).
pub fn algorithm() -> Arg {
    Arg::new(options::ALGORITHM)
        .short('a')
        .long(options::ALGORITHM)
        .action(ArgAction::Set)
        .value_parser(value_parser!(OsString))
        .value_name("TYPE")
        .help("select the digest type to use.  See DIGEST below.")
}

/// `--base64`, `--debug`, `--raw`, `--untagged` (`cksum`).
pub fn cksum_flags() -> Vec<Arg> {
    vec![
        flag(
            options::BASE64,
            None,
            options::BASE64,
            "emit base64-encoded digests, not hexadecimal",
        ),
        flag(
            options::DEBUG,
            None,
            options::DEBUG,
            "indicate which implementation used",
        ),
        flag(
            options::RAW,
            None,
            options::RAW,
            "emit a raw binary digest, not hexadecimal",
        ),
        flag(
            options::UNTAGGED,
            None,
            options::UNTAGGED,
            "create a reversed style checksum, without digest type",
        ),
    ]
}

fn flag(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    a
}

/// `with_check_and_opts`, in GNU's order with GNU's wording.
pub fn check_and_opts() -> Vec<Arg> {
    vec![
        flag(
            options::CHECK,
            Some('c'),
            options::CHECK,
            "read checksums from the FILEs and check them",
        ),
        flag(
            options::IGNORE_MISSING,
            None,
            options::IGNORE_MISSING,
            "don't fail or report status for missing files",
        ),
        flag(
            options::QUIET,
            None,
            options::QUIET,
            "don't print OK for each successfully verified file",
        ),
        flag(
            options::STATUS,
            None,
            options::STATUS,
            "don't output anything, status code shows success",
        ),
        flag(
            options::WARN,
            Some('w'),
            "warn",
            "warn about improperly formatted checksum lines",
        ),
        flag(
            options::STRICT,
            None,
            options::STRICT,
            "exit non-zero for improperly formatted checksum lines",
        ),
    ]
}

/// `with_tag(false)`: `--tag` has no short form here, as in GNU's table.
pub fn tag() -> Arg {
    flag(
        options::TAG,
        None,
        options::TAG,
        "create a BSD-style checksum",
    )
}

/// `with_zero`.
pub fn zero() -> Arg {
    flag(
        options::ZERO,
        Some('z'),
        options::ZERO,
        concat!(
            "end each output line with NUL, not newline,\n",
            "                          and disable file name escaping"
        ),
    )
}

/// `with_binary`, visible (see the table above).
pub fn binary() -> Arg {
    flag(
        options::BINARY,
        Some('b'),
        options::BINARY,
        "read in binary mode",
    )
}

/// `with_text`, visible (see the table above).
pub fn text() -> Arg {
    flag(
        options::TEXT,
        Some('t'),
        options::TEXT,
        "read in text mode (default)",
    )
}

/// The operands: any number, as bytes, in order.
pub fn files() -> Arg {
    Arg::new(options::FILE)
        .num_args(0..)
        .action(ArgAction::Append)
        .value_parser(value_parser!(OsString))
        .hide(true)
        .value_hint(clap::ValueHint::FilePath)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The builders produce the options this utility has, with GNU's shorts.
    #[test]
    fn names_and_shorts() {
        let mut v = check_and_opts();
        v.extend([tag(), zero(), binary(), text(), files()]);
        let got: Vec<(String, Option<char>)> = v
            .iter()
            .map(|a| (a.get_long().unwrap_or_default().to_string(), a.get_short()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("check".to_string(), Some('c')),
                ("ignore-missing".to_string(), None),
                ("quiet".to_string(), None),
                ("status".to_string(), None),
                ("warn".to_string(), Some('w')),
                ("strict".to_string(), None),
                ("tag".to_string(), None),
                ("zero".to_string(), Some('z')),
                ("binary".to_string(), Some('b')),
                ("text".to_string(), Some('t')),
                (String::new(), None), // the positional: it has no long name
            ]
        );
        for a in v.iter().filter(|a| a.get_id() != options::FILE) {
            let shown = a.get_help().map(|h| format!("{h}")).unwrap_or_default();
            assert!(!shown.is_empty(), "{:?} has no help", a.get_id());
        }
    }

    /// A definition clap accepts on its own, so `command()`'s `debug_assert` has less to
    /// blame here for.
    #[test]
    fn builds_a_command() {
        let mut cmd = clap::Command::new("t");
        for a in check_and_opts() {
            cmd = cmd.arg(a);
        }
        for a in [tag(), zero(), binary(), text(), files()] {
            cmd = cmd.arg(a);
        }
        cmd.debug_assert();
    }
}
