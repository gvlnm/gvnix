// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: vendor/uutils-coreutils/src/uu/mktemp/src/mktemp.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`struct Options`, `Options::from`, `DEFAULT_TEMPLATE`, `FALLBACK_TMPDIR`,
// `get_tmpdir_env_or_default`)

// Code copied from vendor/uutils-coreutils (08 §1.1). What is here is upstream's
// `src/uu/mktemp/src/mktemp.rs` option model, adapted to gvnix: the environment is read
// from `ParseCtx` (04 §7 forbids `std::env`), paths are kept as bytes (GNU reads and
// writes them as bytes, and every diagnostic quotes them), and `clap`'s `translate!`
// help text is not available without `uucore` (04 §1). The rest of upstream's file —
// `Params`, the `tempfile`-based creation and its error strings — is either I/O or
// differs from the pinned GNU; `applets/mktemp/UPSTREAM.md` records each case.

use gvnix_applet_api::prelude::*;

/// Parameters that control the path to and name of the temporary file.
///
/// upstream: `src/uu/mktemp/src/mktemp.rs` (`struct Options`), same fields and meaning;
/// `PathBuf`/`OsString` become byte strings.
///
/// The temporary file will be created at
///
/// ```text
/// {directory}/{prefix}{XXX}{suffix}
/// ```
///
/// where `{XXX}` is a sequence of random characters.
#[derive(Clone, Debug)]
pub struct Options {
    /// `-d`: whether to create a temporary directory instead of a file.
    pub directory: bool,

    /// `-u`: whether to just print the name of a file that would have been created.
    pub dry_run: bool,

    /// `-q`: whether to suppress file creation error messages.
    pub quiet: bool,

    /// The directory in which to create the temporary file, resolved: `None` means the
    /// current directory, as in upstream (GNU's `use_dest_dir`, `mktemp.c:178`, `:184`, `:214`).
    pub tmpdir: Option<Vec<u8>>,

    /// `--suffix=SUFF`, as given.
    pub suffix: Option<Vec<u8>>,

    /// `-t`: whether to treat the template argument as a single file path component.
    pub treat_as_template: bool,

    /// The TEMPLATE, as given, or the default one.
    pub template: Vec<u8>,
}

/// The default TEMPLATE (upstream's `DEFAULT_TEMPLATE`; GNU's `default_template`,
/// `src/mktemp.c:37`).
const DEFAULT_TEMPLATE: &[u8] = b"tmp.XXXXXXXXXX";

/// upstream: `FALLBACK_TMPDIR` (`src/uu/mktemp/src/mktemp.rs`); GNU names the same
/// directory at `src/mktemp.c:270` and `:284`.
fn fallback_tmpdir() -> Vec<u8> {
    crate::platform::fallback_tmpdir() // gvnix: the user's folder on Windows
}

/// `$TMPDIR`, when it is set and not empty — GNU tests exactly that (`env && *env`,
/// `src/mktemp.c:265`, `:284`).
///
/// gvnix: `env::var_os` → `ParseCtx::env` (04 §7); `parse()` is given the stage
/// environment for exactly this kind of default (api-0.24).
fn tmpdir_env(c: &ParseCtx) -> Option<Vec<u8>> {
    c.env
        .get(OsStr::new("TMPDIR"))
        .filter(|v| !v.is_empty())
        .map(|v| v.as_encoded_bytes().to_vec()) // gvnix: bytes, not an OsString
}

/// Reads from `TMPDIR` but defaults to `/tmp` if its value is set to the empty string.
///
/// upstream: `get_tmpdir_env_or_default` (same rule, reached through `env::temp_dir()`).
fn tmpdir_env_or_default(c: &ParseCtx) -> Vec<u8> {
    tmpdir_env(c).unwrap_or_else(fallback_tmpdir)
}

/// `Options::from(&matches)`, with the operand list read the same way and the environment
/// taken from `ParseCtx`.
///
/// The rules are upstream's and GNU's: `-p`/`--tmpdir` assign one value whose last
/// assignment wins (`dest_dir_arg`, `src/mktemp.c:176-179,183-186`), an empty value is no value
/// (`:249`, `:262`), no TEMPLATE means the default one and implies `--tmpdir`
/// (`:204-207`), and `-t` puts `$TMPDIR` above `-p` (`:245-251`) while `-p` puts itself
/// above `$TMPDIR` (`:256-262`).
///
/// gvnix: `matches.get_one::<Option<PathBuf>>` for `-p`/`--tmpdir` becomes the raw
/// `OsString` of the two ids with the empty-value rule applied here — one place instead
/// of a clap value parser (`OptionalPathBufParser`), because `parse()` also needs to know
/// whether either option was *present* at all.
pub fn options_from(m: &ArgMatches, c: &ParseCtx) -> Options {
    // upstream: OPT_TMPDIR / OPT_P; the last of the two is the only one clap keeps
    // (`overrides_with`, declared in `args::command`).
    let opt_dir = m
        .get_one::<OsString>("tmpdir")
        .or_else(|| m.get_one::<OsString>("p"))
        .filter(|d| !d.is_empty())
        .map(|d| d.as_encoded_bytes().to_vec());
    // upstream: ARG_TEMPLATE
    let template: Option<Vec<u8>> = m
        .get_one::<OsString>("template")
        .map(|t| t.as_encoded_bytes().to_vec());
    let as_template = m.get_flag("t");
    // GNU sets `use_dest_dir` for `-p`, for `-t`, and for the default TEMPLATE
    // (src/mktemp.c:178,184,214).
    let implied =
        as_template || m.contains_id("tmpdir") || m.contains_id("p") || template.is_none();
    let tmpdir = if !implied {
        None
    } else if as_template {
        Some(tmpdir_env(c).or(opt_dir).unwrap_or_else(fallback_tmpdir))
    } else {
        Some(opt_dir.unwrap_or_else(|| tmpdir_env_or_default(c)))
    };
    Options {
        directory: m.get_flag("directory"),
        dry_run: m.get_flag("dry-run"),
        quiet: m.get_flag("quiet"),
        tmpdir,
        suffix: m
            .get_one::<OsString>("suffix")
            .map(|s| s.as_encoded_bytes().to_vec()),
        treat_as_template: as_template,
        template: template.unwrap_or_else(|| DEFAULT_TEMPLATE.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(args: &[&str], env: &[(&str, &str)]) -> Options {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("mktemp").chain(args.iter().copied()))
            .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"));
        let mut pc = ParseCtx {
            prog: "mktemp".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        pc.env = env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        options_from(&m, &pc)
    }

    /// The `Options` model itself, on bytes: `-p`/`--tmpdir` last-wins, empty means
    /// unset, and the two precedences.
    #[test]
    fn options_model() {
        assert_eq!(
            o(&[], &[]).tmpdir.as_deref(),
            Some(fallback_tmpdir().as_slice())
        );
        assert_eq!(o(&[], &[]).template, DEFAULT_TEMPLATE);
        assert_eq!(
            o(&["-p", "a"], &[("TMPDIR", "/t")]).tmpdir.as_deref(),
            Some("a".as_bytes())
        );
        assert_eq!(
            o(&["-p", "a", "--tmpdir=b"], &[]).tmpdir.as_deref(),
            Some("b".as_bytes())
        );
        assert_eq!(
            o(&["--tmpdir=b", "-p", "a"], &[]).tmpdir.as_deref(),
            Some("a".as_bytes())
        );
        assert_eq!(
            o(&["-p", "a", "--tmpdir"], &[("TMPDIR", "/t")])
                .tmpdir
                .as_deref(),
            Some("/t".as_bytes())
        );
        assert_eq!(
            o(&["-t", "-p", "a"], &[("TMPDIR", "/t")]).tmpdir.as_deref(),
            Some("/t".as_bytes())
        );
        assert_eq!(
            o(&["-t", "-p", "a"], &[]).tmpdir.as_deref(),
            Some("a".as_bytes())
        );
        assert_eq!(o(&["fXXX"], &[]).tmpdir, None, "no -p/-t: the cwd");
        assert_eq!(
            o(&["--tmpdir="], &[]).tmpdir.as_deref(),
            Some(fallback_tmpdir().as_slice())
        );
        assert!(o(&["-dq", "-u", "fXXX"], &[]).directory);
    }
}
