// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: `uumain`'s printing
// loop becomes the pure `collect` below (04 §4 — an applet decides, the core writes), the
// process environment (`env::var_os`, `print_all_env_vars`) becomes the stage environment the
// caller hands in (04 §7), `LineEnding::from_zero_flag` becomes `PrintenvArgs::separator`,
// and `UResult`/`Err(1.into())` becomes the `failed` flag `run()` reports through
// `StageIo::set_failed`. Every copied item carries its `// upstream:` marker; `UPSTREAM.md`
// records the approach per item.

use gvnix_applet_api::prelude::*;

/// What the variables decide: the entries `printenv` prints, in the order it prints them,
/// and whether it must exit 1.
///
/// The pairs are borrowed from the stage environment, so a run copies nothing: an
/// environment is already in memory, and `printenv` prints each entry once (spec card §9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report<'a> {
    /// `(name, value)` of every entry to print. The name is the environment's own name when
    /// every variable is listed, and the operand as given when names were given (measured:
    /// `printenv HOME` prints only the value, so the name is there for the rows and the
    /// query, not for the text).
    pub entries: Vec<(&'a OsStr, &'a OsStr)>,
    /// GNU's `error_found`, and its `exit_status = EXIT_FAILURE`: one unset name, or one
    /// operand that is no name, is enough, and the run prints everything it found first.
    pub failed: bool,
}

/// upstream: src/uu/printenv/src/printenv.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`, from `let variables` to `if error_found`). `all` is the stage environment in
/// the order the core lists it (spec card §7 pitfall 5), `lookup` is this platform's name
/// comparison (`src/platform/`).
pub fn collect<'a, I, L>(names: &'a [OsString], all: I, lookup: L) -> Report<'a>
where
    I: Iterator<Item = (&'a OsStr, &'a OsStr)>,
    L: Fn(&OsStr) -> Option<&'a OsStr>,
{
    // upstream: `if variables.is_empty() { print_all_env_vars(separator)?; return Ok(()); }`
    if names.is_empty() {
        return Report {
            entries: all.collect(),
            failed: false,
        };
    }
    // upstream: `for env_var in variables { … }`.
    let mut report = Report::default();
    for name in names {
        // upstream: `if env_var.contains('=') { error_found = true; continue; }` — the
        // operand is no name, so nothing is printed for it (spec card §7 pitfall 2).
        if is_assignment(name) {
            report.failed = true;
            continue;
        }
        // upstream: `if let Some(var) = env::var_os(env_var) { write it } else { error_found
        // = true }` — an unset name prints nothing, not even the separator (measured:
        // `printenv -0 NOPE` writes 0 bytes).
        match lookup(name) {
            Some(value) => report.entries.push((name.as_os_str(), value)),
            None => report.failed = true,
        }
    }
    report
}

/// upstream: src/uu/printenv/src/printenv.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69, the
/// `env_var.contains('=')` test. GNU 9.4's own version of it is
/// `strchr (envvar, '=') ? nullptr : getenv (envvar)` (`printenv.c:112`), which answers the
/// same way: an operand with an `=` in it is not looked up at all.
pub fn is_assignment(name: &OsStr) -> bool {
    name.as_encoded_bytes().contains(&b'=')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stage environment, in the order the core lists it.
    fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    /// `collect` over that environment, with the platform's exact-byte name comparison.
    fn run(names: &[&str], pairs: &[(&str, &str)]) -> (Vec<(String, String)>, bool) {
        let e = env(pairs);
        let lookup = |n: &OsStr| {
            e.iter()
                .find(|(k, _)| k.as_os_str() == n)
                .map(|(_, v)| v.as_os_str())
        };
        let names: Vec<OsString> = names.iter().map(OsString::from).collect();
        let r = collect(
            &names,
            e.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())),
            lookup,
        );
        let entries = r
            .entries
            .iter()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect();
        (entries, r.failed)
    }

    /// No operand: every entry, in the order the environment gives them, and exit 0 whatever
    /// the environment holds.
    #[test]
    fn with_no_names_it_lists_the_whole_environment_in_its_order() {
        assert_eq!(
            run(&[], &[("A", "1"), ("C", "3"), ("B", "2")]),
            (
                vec![
                    ("A".into(), "1".into()),
                    ("C".into(), "3".into()),
                    ("B".into(), "2".into())
                ],
                false
            )
        );
        assert_eq!(
            run(&[], &[]),
            (Vec::new(), false),
            "an empty environment is empty"
        );
    }

    /// §7 pitfall 1: the order and the repeats are the operands', not the environment's.
    #[test]
    fn named_entries_come_in_operand_order_and_repeat_as_often_as_named() {
        assert_eq!(
            run(&["C", "A", "C"], &[("A", "1"), ("B", "2"), ("C", "3")]).0,
            vec![
                ("C".into(), "3".into()),
                ("A".into(), "1".into()),
                ("C".into(), "3".into())
            ]
        );
    }

    /// An unset name prints nothing and makes the run fail; the entries around it are
    /// printed first (measured: `printenv HOME NOPE HOME`).
    #[test]
    fn an_unset_name_fails_the_run_without_printing_anything() {
        assert_eq!(run(&["NOPE"], &[("A", "1")]), (Vec::new(), true));
        assert_eq!(
            run(&["A", "NOPE", "A"], &[("A", "1")]).0,
            vec![("A".into(), "1".into()), ("A".into(), "1".into())]
        );
        assert!(run(&["A", "NOPE", "A"], &[("A", "1")]).1);
    }

    /// §7 pitfall 2: an operand containing `=` is no name — not even when an entry of that
    /// very name exists (upstream's `test_ignore_equal_var` sets `a=b=c` in the environment).
    #[test]
    fn an_operand_with_an_equals_sign_is_never_looked_up() {
        assert_eq!(run(&["a=b"], &[("a=b", "c")]), (Vec::new(), true));
        assert_eq!(
            run(&["KEY", "a=b"], &[("KEY", "VALUE"), ("a=b", "c")]),
            (vec![("KEY".into(), "VALUE".into())], true)
        );
        assert_eq!(run(&["a=b=c"], &[("a=b=c", "d")]), (Vec::new(), true));
        // an empty name is no name in any real environment (glibc's `setenv("")` is EINVAL),
        // so the operand is simply not found
        assert_eq!(
            run(&[""], &[("A", "1")]),
            (Vec::new(), true),
            "the empty operand"
        );
    }

    /// `-`, `--`, `--null` and an empty operand are names like any other (measured: exit 1,
    /// nothing printed, no diagnostic), so they reach the lookup.
    #[test]
    fn odd_operands_are_looked_up_like_names() {
        assert_eq!(run(&["-"], &[]), (Vec::new(), true));
        assert_eq!(run(&["--"], &[]), (Vec::new(), true));
        assert_eq!(
            run(&["-"], &[("-", "dash")]),
            (vec![("-".into(), "dash".into())], false)
        );
    }

    /// The `=` test is about bytes, not about text: it is what makes a name a name.
    #[test]
    fn an_assignment_is_recognised_by_its_bytes() {
        assert!(is_assignment(OsStr::new("A=B")));
        assert!(is_assignment(OsStr::new("=")));
        assert!(!is_assignment(OsStr::new("")));
        assert!(!is_assignment(OsStr::new("A")));
    }
}
