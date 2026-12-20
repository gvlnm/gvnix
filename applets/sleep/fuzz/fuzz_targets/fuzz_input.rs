#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card.
use libfuzzer_sys::fuzz_target;

// gvnix/sleep: `sleep` reads no input port, and the spec card gives it no fixed argument set,
// so the generated shape (`run(&[], data)`) could only ever reach "missing operand". The
// bytes are used for the thing the applet really parses — one NUMBER[SUFFIX] operand — and
// are *also* handed over as stdin, which the applet must ignore without ever reading it.
// The wall-clock guard is the same as in fuzz_args (see the note there).
const MAX_SLEEP: std::time::Duration = std::time::Duration::from_millis(10);

fuzz_target!(|data: &[u8]| {
    let arg = String::from_utf8_lossy(data);
    let args = [arg.as_ref()];
    let run = if applet_sleep::Sleep::planned_interval(&args).is_some_and(|d| d > MAX_SLEEP) {
        &["0.000001"][..]
    } else {
        &args[..]
    };
    let _ = gvnix_applet_api::testing::run::<applet_sleep::Sleep>(run, data);
});
