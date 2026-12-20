//! GNU's words for usage errors that clap reports (registry.rs `clap_message`).

use std::process::{Command, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn run(args: &[&str]) -> (i32, String) {
    let o = Command::new(GVNIX)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run gvnix");
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// A bare `-` past the last operand is an extra operand, not an empty option name
/// (release sweep 7, 2026-12-11: `to jsonl out.jsonl -` said `invalid option -- ''`).
#[test]
fn a_bare_dash_too_many_is_an_extra_operand() {
    let dir = std::env::temp_dir().join(format!("gvnix-usage-words-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let out = dir.join("out.jsonl");
    let (code, err) = run(&["to", "jsonl", out.to_str().expect("utf-8 path"), "-"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.starts_with("to: extra operand '-'\n"), "{err}");
    assert!(!out.exists(), "nothing is written on a usage error");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A real unknown short option keeps GNU's `invalid option -- 'X'`.
#[test]
fn an_unknown_short_option_keeps_its_words() {
    let (code, err) = run(&["to", "-Q", "jsonl"]);
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("invalid option -- 'Q'"), "{err}");
}
