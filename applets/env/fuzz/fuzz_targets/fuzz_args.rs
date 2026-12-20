#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
//
// `env`'s own input data is its arguments, and the one parser with a state machine of its
// own is `-S` (src/upstream/split_iterator.rs). A mutated vector almost never starts an
// argument with `-S`, so each vector is run twice: as typed, and with its first argument
// become the `-S` string. Both runs go through the core's option check and `args::scan`, and
// a `-S` word is re-read as an argument — so the same bytes are tried as options, as
// `NAME=VALUE` and as a command name (which the fuzz sandbox refuses to run, 04 §4).
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_env::Env>(&args, b"");
    if let Some(first) = args.first() {
        let split = format!("-S{first}");
        let mut twice: Vec<&str> = vec![split.as_str()];
        twice.extend(args.iter().skip(1));
        let _ = gvnix_applet_api::testing::run::<applet_env::Env>(&twice, b"");
    }
});
