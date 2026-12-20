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
    // `-r` with no `-n` does not end by itself (04 §2 "`unbounded`", spec card §7.4: the
    // reference's repeat loop runs until the reader stops, `shuf.c:596-612`), and the
    // in-process harness has no way to stop a stage: `RunCtx`'s cancellation flag is
    // created inside `testing::run` and nothing outside it can set it. So the target asks
    // the applet what its arguments declare and leaves those vectors to the golden cases
    // `shuf-early-close-endless` and `shuf-cancel`, which do bound the run (`during:` and
    // `signal:` steps, 06 §4). Everything the fuzzer finds about `-r` before the endless
    // output — the option match, `-r` with `-n 0`, the "no lines to repeat" refusal, the
    // value errors — is still run here: parsing and planning happen before `run`.
    //
    // That is the only skip. A repeat *into an `-o` file* used to need one too: G9's 1 MiB
    // output cap reached only the stage's stdout, so `-r -n 5551555555555 -e a -o out`
    // filled 245 MB of the scratch tree in the 5 s one input may take (measured here, and
    // the reason for `CONTRACT_REQUEST.md` §2). api-0.96 answered it: `xtask fuzz` sets
    // `GVNIX_TEST_MAX_FILE_BYTES=16777216` and the in-process runner applies it to the
    // sandbox (`gvnix_sys::limit_file_size`), so a file a fuzzed argument names stops at
    // 16 MiB with `EFBIG` and the run ends in an ordinary write error — re-measured for
    // that cap in `NOTES.md` ("Measured facts worth keeping"), and pinned by
    // `a_write_past_the_test_file_cap_is_the_ordinary_write_error`.
    let applet = Registration::new::<applet_shuf::Shuf>().applet();
    let mut argv = vec![std::ffi::OsString::from("shuf")];
    argv.extend(args.iter().map(std::ffi::OsString::from));
    let pctx = ParseCtx {
        prog: "shuf".into(),
        args: argv.clone(),
        ..Default::default()
    };
    if let Ok(parsed) = applet.parse(&argv, &pctx)
        && applet.unbounded(&parsed)
    {
        return;
    }
    let _ = gvnix_applet_api::testing::run::<applet_shuf::Shuf>(&args, b"");
});
