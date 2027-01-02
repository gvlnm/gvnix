use super::*;

fn at(text: &str) -> Answer {
    answer(&line::read(text).words)
}

fn words(text: &str) -> Vec<String> {
    at(text).items.into_iter().map(|i| i.0).collect()
}

#[test]
fn each_kind_of_word() {
    for (text, some, none) in [
        ("gvnix ", &["ls", "ports", "completion"][..], &["[x"][..]),
        ("gvnix l", &["ls", "ln", "locate"], &["cat"]),
        ("gvnix --l", &["--list"], &["ls"]),
        ("gvnix ls --si", &["--si", "--size"], &["--sort="]),
        ("gv-ls --sq", &["--sql"], &[]),
        ("ls --sor", &["--sort="], &[]),
        ("ls --sort=", &["--sort=size", "--sort=time"], &["size"]),
        ("ls --sort=si", &["--sort=size"], &["--sort=time"]),
        ("ls -", &["--all", "--sql"], &["-a"]),
        ("ls -l", &["-l"], &[]),
        ("ls --emit ", &["jsonl", "csv", "fmt:"], &[]),
        (
            "ls --emit=c",
            &["--emit=csv", "--emit=cbor"],
            &["--emit=jsonl"],
        ),
        ("ls -l --sql \"WHERE si", &["WHERE size"], &["WHERE name"]),
        (
            "ls --sql \"WHERE size > 1 or",
            &["WHERE size > 1 ORDER BY"],
            &[],
        ),
        ("ls --sql \"SELECT up", &["SELECT upper("], &[]),
        ("ls --sql \"", &["WHERE", "SELECT"], &["size"]),
        ("ls --select name,", &["name,size"], &["name,name"]),
        ("ls --out_BIG=\"si", &["--out_BIG=size"], &[]),
        ("ls --port ", &["out=", "err="], &[]),
        ("ls --port out=s", &["out=s3://"], &["out=mqtt://"]),
        ("ls --port out=h", &[], &["out=https://"]),
        ("wc --port in=h", &["in=https://"], &[]),
        ("cat x | gvnix sort --che", &["--check="], &[]),
        ("gvnix ls __p__ so", &["sort"], &["ports"]),
        ("gvnix ls __p__ sort --rev", &["--reverse"], &[]),
        ("gvnix describe ls --al", &["--all", "--almost-all"], &[]),
        ("gvnix ports ", &["list", "new"], &[]),
        ("gvnix secret se", &["set"], &["list"]),
        ("gvnix completion ", &["bash", "zsh", "fish"], &[]),
        ("echo a --g", &["--gvnix"], &[]),
        ("echo a --gvnix --em", &["--emit"], &[]),
    ] {
        let w = words(text);
        for s in some {
            assert!(w.iter().any(|x| x == s), "{text}: no {s} in {w:?}");
        }
        for s in none {
            assert!(!w.iter().any(|x| x == s), "{text}: {s} in {w:?}");
        }
    }
    for (text, paths) in [
        ("ls ", Paths::Files),
        ("ls -- -", Paths::Files),
        ("ls --sql \"WHERE name = 'si", Paths::None),
        ("rmdir ", Paths::Dirs),
        ("cp --target-directory=", Paths::Dirs),
        ("gvnix install-links --plain ", Paths::Dirs),
        ("grep -f ", Paths::Files),
        ("unzip -l ", Paths::Files),
        ("zip -r a.zip ", Paths::Files),
        ("echo a -", Paths::Files),
        ("kill ", Paths::None),
    ] {
        let a = at(text);
        assert_eq!((a.paths, a.items.len()), (paths, 0), "{text}: {a:?}");
    }
    assert!(at("ls --sor").open && at("ls --select n").open && !at("ls --revers").open);
}

/// No applet is forgotten: every long option of every applet completes, unless the applet itself
/// says that gvnix does not have it, and so do the common ones.
#[test]
fn every_option_of_every_applet() {
    let (mut n, mut not) = (0, Vec::new());
    for a in registered().into_iter().filter(|a| !a.verbatim_args()) {
        let name = a.meta().name;
        let cmd = a.command();
        let got = words(&format!("gvnix {name} --"));
        for arg in cmd
            .get_arguments()
            .filter(|x| !x.is_hide_set() && !x.is_positional())
        {
            if let Some(l) = arg.get_long() {
                let l = format!("--{l}");
                if got.iter().any(|g| g.trim_end_matches('=') == l) {
                    n += 1;
                } else {
                    not.push(format!("{name} {l}"));
                    let some = values::of(name, &l).and_then(|v| v.first()).unwrap_or(&"1");
                    assert!(
                        refused(a, &l) || refused(a, &format!("{l}={some}")),
                        "{name} {l}"
                    );
                }
            }
        }
        for c in split::CLAIMABLE
            .iter()
            .filter(|c| !a.claimed_options().contains(c))
        {
            assert!(got.contains(&format!("--{c}")), "{name} --{c}");
        }
    }
    eprintln!("{n} options; gvnix does not have: {not:?}");
    // each was checked above; more of them would mean that an applet lost an option
    assert!(n >= 1041 && not.len() <= 138, "{n}, not {}", not.len());
}

/// Every value offered is one that the applet takes, and it has the option.
#[test]
fn every_value_is_taken() {
    let (mut n, mut wrong) = (0, Vec::new());
    for a in registered() {
        let name = a.meta().name;
        for arg in a.command().get_arguments() {
            let Some(l) = arg.get_long().map(|l| format!("--{l}")) else {
                continue;
            };
            if values::of(name, &l).is_none() {
                continue;
            }
            for w in words(&format!("gvnix {name} {l}=")) {
                n += 1;
                let taken = [&[][..], &["1"], &["1", "2"], &["-c", "1"]]
                    .iter()
                    .any(|operands| {
                        let mut argv = vec![name, &w];
                        argv.extend(*operands);
                        let argv: Vec<OsString> = argv.iter().map(OsString::from).collect();
                        crate::query::parse(a, &argv).is_ok()
                    });
                if !taken {
                    wrong.push(format!("{name} {w}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(n > 80, "{n}");
    for (applet, option, _) in values::all().iter().filter(|r| r.0 != "*") {
        let a = find(applet).unwrap_or_else(|| panic!("{applet}"));
        let has = a
            .command()
            .get_arguments()
            .any(|x| Some(&option[2..]) == x.get_long());
        assert!(has, "{applet} has no {option}");
    }
}

#[test]
fn a_word_goes_back_into_its_quote() {
    let l = |t| line::read(t);
    assert_eq!(
        l("ls --sql \"WHERE si").written("WHERE size"),
        "\"WHERE size"
    );
    assert_eq!(l("ls --sql='si").written("--sql=size"), "--sql='size");
    assert_eq!(l("ls --so").written("--sort="), "--sort=");
}

/// What `gvnix sh` gets: only for our commands, as it is written on the line.
#[test]
fn the_answer_for_our_own_shell() {
    let c = in_shell("true; ls --sql \"WHERE siz").expect("ls is ours");
    assert_eq!((c.start, c.open), (15, true));
    assert_eq!(c.words, ["\"WHERE size"]);
    for not in ["l", "ls ", "ls afile", "git --", "ls > --", "./script --"] {
        assert!(in_shell(not).is_none(), "{not}");
    }
}

/// No package can take a word that `gvnix` has for itself.
#[test]
fn packages_cannot_take_our_words() {
    for (w, ..) in COMMANDS {
        assert!(gvnix_pkg::cmd::is_taken(w), "{w}");
    }
    assert!(gvnix_pkg::cmd::is_taken("ls"));
}
