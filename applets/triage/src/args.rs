use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): the core's reserved routing options
// (`--out_<P>=COND`, `--err_<P>=COND`, `--port`, `--routes=@file.yaml`, 04 §8) are applied
// by the runner to what the stage emits — `triage` defines and parses none of them (never
// name them here: `lint-applet` refuses it). What `triage` owns is `--mode`; the pilot's
// other values and every `--matcher` engine are F8 (card §3): visible in `--help`, refused
// by `parse` with `UsageError::unsupported` (08 §2).

/// The routing mode (spec card §2). `First` — the first condition that holds takes the row
/// (02 §6) — is the default and the only value in the pilot; `All` and `Goto` are F8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    First,
}

#[derive(Clone, Debug)]
pub struct TriageArgs {
    pub mode: Mode,
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    clap::Command::new("triage")
        .infer_long_args(true)
        .about("Triage rows into ports: each row goes to the first port whose condition holds, the rest pass through")
        // The routing options are the core's reserved ones (04 §8) — never defined here,
        // only named in the help so `triage --help` points at them (G11 checks they are
        // listed; `lint-applet` refuses a definition, which this is not).
        .after_help("Routing is the core's: --out_<P>=COND and --err_<P>=COND send the rows their \ncondition holds to the port --port P=URI names; --routes=@file.yaml reads the \nrules from a file. `triage` defines none of them and passes every row through. \nSee docs/04-linkage-contract.md §8.")
        .arg(
            Arg::new("mode")
                .long("mode")
                .value_parser(["first", "all", "goto"])
                .default_value("first")
                .help("Routing mode: 'first' — the first matching rule wins (default); 'all' and 'goto' are F8, not supported yet"),
        )
        .arg(
            Arg::new("matcher")
                .long("matcher")
                .value_parser(["radix", "aho", "regexset", "hash"])
                .help("Condition matcher engine: 'radix', 'aho', 'regexset', 'hash' are F8, not supported yet"),
        )
        .arg(
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<TriageArgs, UsageError> {
    // The default is `first`; anything else is an F8 value of a visible option (card §3),
    // refused whole — no half-implementing (08 §2).
    let mode = match m.get_one::<String>("mode").map(String::as_str) {
        None | Some("first") => Mode::First,
        Some(v) => return Err(UsageError::unsupported(&format!("--mode={v}"))),
    };
    // Every matcher engine of the pilot is F8 (card §3 lists the only ones): the core's
    // predicate matcher is the default and takes no flag.
    if let Some(v) = m.get_one::<String>("matcher") {
        return Err(UsageError::unsupported(&format!("--matcher={v}")));
    }
    Ok(TriageArgs {
        mode,
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<TriageArgs, UsageError> {
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(
            std::iter::once(OsString::from("triage")).chain(argv.iter().cloned()),
        );
        let m = m.expect("clap");
        parse(
            &m,
            &ParseCtx {
                prog: "triage".into(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn defaults_are_first_and_no_operands() {
        let a = p(&[]).expect("parse");
        assert_eq!(a.mode, Mode::First);
        assert!(a.operands.is_empty());
    }

    #[test]
    fn mode_first_is_accepted() {
        assert_eq!(p(&["--mode=first"]).expect("parse").mode, Mode::First);
    }

    #[test]
    fn the_f8_modes_are_refused_whole() {
        // card §3: --mode=all|goto stay in --help, parse refuses them
        let e = p(&["--mode=all"]).expect_err("refused");
        assert!(
            e.message
                .contains("option '--mode=all' is not supported by gvnix yet"),
            "{e}"
        );
        let e = p(&["--mode=goto"]).expect_err("refused");
        assert!(
            e.message
                .contains("option '--mode=goto' is not supported by gvnix yet"),
            "{e}"
        );
    }

    #[test]
    fn every_matcher_is_refused() {
        // card §3: --matcher=radix|aho|regexset|hash are F8
        for m in ["radix", "aho", "regexset", "hash"] {
            let e = p(&[&format!("--matcher={m}")]).expect_err("refused");
            assert!(
                e.message.contains(&format!(
                    "option '--matcher={m}' is not supported by gvnix yet"
                )),
                "{e}"
            );
        }
    }

    #[test]
    fn operands_are_collected() {
        let a = p(&["a.txt", "b.txt"]).expect("parse");
        assert_eq!(
            a.operands,
            vec![OsString::from("a.txt"), OsString::from("b.txt")]
        );
    }

    #[test]
    fn help_lists_the_f8_options() {
        // 08 §2: out-of-scope flags stay visible in --help
        let h = command().render_help().to_string();
        for s in ["--mode", "--matcher", "first"] {
            assert!(h.contains(s), "{s} missing from --help");
        }
    }
}
