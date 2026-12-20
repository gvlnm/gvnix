#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
use libfuzzer_sys::fuzz_target;
use gvnix_applet_api::{ParseCtx, Registration};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    // A following run does not end by itself (04 §8, `AppletImpl::unbounded`), and the
    // in-process harness has no way to stop a stage: `RunCtx`'s cancellation flag is
    // created inside `testing::run` and nothing outside it can set it. So the target asks
    // the applet what its arguments declare and leaves those vectors to the golden cases
    // `tail-follow-*` / `tail-F-*`, which do bound the run (`during:` and `signal:`
    // steps, 06 §4). Everything the fuzzer finds about `-f`, `-F` and `--follow` before
    // the first wait — the option match, the value list, the obsolete `-NUMf` forms, the
    // warnings — is still run here: parsing and planning happen before `run`.
    let applet = Registration::new::<applet_tail::Tail>().applet();
    let mut argv = vec![std::ffi::OsString::from("tail")];
    argv.extend(args.iter().map(|a| std::ffi::OsString::from(a)));
    let pctx = ParseCtx {
        prog: "tail".into(),
        args: argv.clone(),
        ..Default::default()
    };
    if let Ok(parsed) = applet.parse(&argv, &pctx) {
        if applet.unbounded(&parsed) {
            return;
        }
    }
    let _ = gvnix_applet_api::testing::run::<applet_tail::Tail>(&args, b"");
});
