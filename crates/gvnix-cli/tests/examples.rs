//! `--examples[=WORD]` (api-0.140): every applet prints its USAGE.md's examples, embedded
//! in the binary, through the real binary.

use std::process::{Command, Output};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn gvnix(args: &[&str]) -> Output {
    Command::new(GVNIX)
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", "/nonexistent")
        .output()
        .expect("spawn gvnix")
}

fn text(o: &Output) -> (String, String, Option<i32>) {
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code(),
    )
}

#[test]
fn an_applet_prints_its_groups_with_comments() {
    let (out, err, code) = text(&gvnix(&["sort", "--examples"]));
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.starts_with("Examples of sort (`sort --examples=WORD`"),
        "{out}"
    );
    assert!(
        out.contains("\nAs GNU `sort`\n  gvnix sort fruit.txt "),
        "{out}"
    );
    assert!(out.contains("# whole lines"), "{out}");
}

#[test]
fn a_word_picks_groups_and_examples() {
    let (out, _, code) = text(&gvnix(&["sort", "--examples=sql"]));
    assert_eq!(code, Some(0));
    assert!(out.contains("--sql") && !out.contains("As GNU"), "{out}");
    let (out, err, code) = text(&gvnix(&["sort", "--examples=zz-no-such-word"]));
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (Some(1), "", "sort: no example matches 'zz-no-such-word'\n")
    );
}

#[test]
fn the_shared_page_and_the_marker() {
    let (out, _, code) = text(&gvnix(&["--examples"]));
    assert_eq!(code, Some(0));
    assert!(
        out.starts_with("Examples of gvnix (`gvnix --examples=WORD`"),
        "{out}"
    );
    // a verbatim applet's words stay its own; after the marker the option is gvnix's
    let (out, _, _) = text(&gvnix(&["echo", "--examples"]));
    assert_eq!(out, "--examples\n");
    let (out, _, code) = text(&gvnix(&["echo", "--gvnix", "--examples"]));
    assert_eq!(code, Some(0));
    assert!(out.starts_with("Examples of echo"), "{out}");
}

#[test]
fn only_the_exact_name_is_the_cores() {
    // after `--` it is an operand; an abbreviation is the applet's (sort has no such option)
    let (out, err, code) = text(&gvnix(&["sort", "--", "--examples"]));
    assert_eq!(code, Some(2), "{out}{err}");
    assert!(
        err.contains("--examples") && !out.contains("Examples of"),
        "{err}"
    );
    let (out, err, code) = text(&gvnix(&["sort", "--exam"]));
    assert_eq!(code, Some(2), "{out}{err}");
    assert!(err.contains("'--exam'"), "{err}");
}

#[test]
fn every_applet_has_examples() {
    let list = String::from_utf8(gvnix(&["--list"]).stdout).unwrap();
    let mut none = Vec::new();
    for name in list.lines().filter(|n| *n != "demo") {
        let (out, err, code) = text(&gvnix(&[name, "--gvnix", "--examples"]));
        if code != Some(0) || !out.starts_with(&format!("Examples of {name} ")) {
            none.push(format!("{name}: {code:?} {err}"));
        }
    }
    assert!(none.is_empty(), "no examples: {none:?}");
}
