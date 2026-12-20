#![no_main]
// G9: random input bytes through a set of scripts that exercise the engine: substitution
// with groups and case conversion, hold space, branches, `N`/`D`, `l`, -z.
use libfuzzer_sys::fuzz_target;

const SCRIPTS: &[&[&str]] = &[
    &["s/\\(.\\)\\(.\\)/\\U\\2\\E\\1/g"],
    &["-E", "s/(a|ab)(c|bcd)?/[\\1|\\2]/g;s/x*/-/2g"],
    &["1!G;h;$!d"],
    &[":a;N;$!ba;s/\\n/,/g"],
    &["$!N;P;D"],
    &["-n", "l;/[[:digit:]]/p;$="],
    &["-z", "y/abc/xyz/;s/^/>/M"],
    &["-s", "0,/e/s//E/;2~3d;$a end"],
];

fuzz_target!(|data: &[u8]| {
    for s in SCRIPTS {
        let _ = gvnix_applet_api::testing::run::<applet_sed::Sed>(s, data);
    }
});
