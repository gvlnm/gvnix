#![no_main]
// G9: random bytes, used two ways.
//
// `env` reads no input (spec card §2, `Input: None`), so stdin bytes can reach it only as
// arguments — which is where its own state machine lives. The bytes are therefore run as a
// `-S` string (the splitter's whole grammar: quotes, escapes, `${VAR}`, `#`) and, as the
// scaffold has it, as stdin with no arguments at all (the print path, with whatever
// environment the harness gives it).
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = gvnix_applet_api::testing::run::<applet_env::Env>(&[], data);
    let text = String::from_utf8_lossy(data);
    let arg = format!("-S{text}");
    let _ = gvnix_applet_api::testing::run::<applet_env::Env>(&["-i", arg.as_str()], b"");
    let _ = gvnix_applet_api::testing::run::<applet_env::Env>(&[arg.as_str()], b"");
});
