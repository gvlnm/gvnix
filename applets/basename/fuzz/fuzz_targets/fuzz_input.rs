#![no_main]
// G9: random input bytes. `basename` reads no input stream — its input is its NAME
// arguments — so this target feeds the bytes as a NAME, through the paths that do work:
// the single-name form, the same string as its own SUFFIX (the "suffix equal to the whole
// name" pitfall, spec card §7.3), and `-a -z` with a suffix. `testing::run` takes `&str`,
// so invalid UTF-8 in the fuzz data is normalized before it reaches the applet; argument
// bytes as such are covered by `fuzz_args`, and the invalid-UTF-8 path by the ported
// upstream test `test_invalid_utf8_args`.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data).into_owned();
    let t = text.as_str();
    let _ = gvnix_applet_api::testing::run::<applet_basename::Basename>(&[t], b"");
    let _ = gvnix_applet_api::testing::run::<applet_basename::Basename>(&[t, t], b"");
    let _ = gvnix_applet_api::testing::run::<applet_basename::Basename>(&["-a", "-z", t, "/x/y"], b"");
    let _ = gvnix_applet_api::testing::run::<applet_basename::Basename>(&[t, ".h"], b"");
});
