#![no_main]
// G9: random input bytes. `echo` reads no input stream — its input is its arguments — so
// this target feeds the bytes as an operand, once without `-e` (byte passthrough) and once
// with `-e` (the escape decoder: \0NNN, \xHH, \c, truncated escapes). `testing::run` takes
// `&str`, so invalid UTF-8 in the fuzz data is normalized before it reaches the applet;
// argument bytes as such are covered by `fuzz_args`, and the invalid-UTF-8 path by the
// ported uutils tests `non_utf_8` and `non_utf_8_hex_round_trip`.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data).into_owned();
    let _ = gvnix_applet_api::testing::run::<applet_echo::Echo>(&[text.as_str()], b"");
    let _ = gvnix_applet_api::testing::run::<applet_echo::Echo>(&["-e", text.as_str()], b"");
    let _ = gvnix_applet_api::testing::run::<applet_echo::Echo>(&["-n", "-e", text.as_str()], b"");
});
