#![no_main]
// G9: random input bytes.
//
// gvnix/mktemp: the generated shape (`run(&[], data)`) is a valid case for this applet — it
// is the default TEMPLATE with the bytes offered on a port `mktemp` never reads — but it
// creates one file per iteration and nothing else. `mktemp`'s input is its arguments, so the
// bytes are used as the TEMPLATE (suffixes, separators, invalid UTF-8 after the lossy
// conversion, names with control characters), and they are *also* handed over as stdin,
// which the stage must ignore without ever reading it. As in `fuzz_args`, each run's name is
// removed afterwards (`mod cleanup`, the same file in both targets).
use libfuzzer_sys::fuzz_target;

mod cleanup;

fuzz_target!(|data: &[u8]| {
    // 1. the default TEMPLATE, with the bytes on a port that must not be read
    let out = gvnix_applet_api::testing::run::<applet_mktemp::Mktemp>(&[], data);
    cleanup::after_run(&out.stdout);

    // 2. the bytes as the TEMPLATE: the X rules, the suffix rules, and the quoting of
    //    whatever they spell. `XXX` is appended so the name rules can be reached at all;
    //    a `/` or a `-` anywhere in the bytes takes a different diagnostic path instead.
    let text = String::from_utf8_lossy(data).into_owned();
    for args in [
        vec![text.as_str()],
        vec![text.as_str(), "--suffix", ".txt"],
        vec!["-d", "-p", text.as_str()],
        vec!["-t", text.as_str()],
        vec!["-u", "-q", text.as_str()],
    ] {
        let out = gvnix_applet_api::testing::run::<applet_mktemp::Mktemp>(&args, data);
        cleanup::after_run(&out.stdout);
    }
});
