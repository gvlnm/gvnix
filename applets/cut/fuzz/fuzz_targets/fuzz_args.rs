#![no_main]
// G9: mutate argument vectors (NUL-separated) with a fixed stdin.
//
// gvnix: the scaffold passed an empty stdin, which only ever exercises the option parser.
// The bytes here are a small record set covering all three modes (TAB, comma, NUL-free),
// so an argument vector that parses also runs a cutter.
use libfuzzer_sys::fuzz_target;

const STDIN: &[u8] = b"a\tb,c\t\nd,,e\nno-delimiter\n\t\nf\0g\n";

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text
        .split('\0')
        .filter(|a| !a.is_empty())
        .take(16)
        .collect();
    let _ = gvnix_applet_api::testing::run::<applet_cut::Cut>(&args, STDIN);
});
