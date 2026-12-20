#![no_main]
// G9: random stdin bytes. The generated target only ever encoded, which leaves the decoder
// — the half of this applet where the bugs are — unexercised. So the bytes are used three
// ways: decoded as they are, and encoded and decoded back (a round trip must return the
// input), and encoded with a mutated wrap column, which is what moves the line breaks
// around in what the decoder then reads.
use libfuzzer_sys::fuzz_target;
use gvnix_applet_api::testing::{RunOutput, run};

const APPLET: &str = "base64";

fn r(args: &[&str], stdin: &[u8]) -> RunOutput {
    run::<applet_base64::Base64>(args, stdin)
}

fuzz_target!(|data: &[u8]| {
    // 1. decode whatever the fuzzer made. Any result is fine — no panic, no hang.
    let _ = r(&["-d"], data);
    let _ = r(&["-d", "-i", "-w", "0"], data);

    // 2. encode, then decode what the encoder produced: the bytes must come back. The
    //    wrap column comes from the data, so the encoded text carries newlines in
    //    positions the decoder has to skip.
    let wrap = if data.is_empty() {
        "0".to_string()
    } else {
        (data[0] % 40).to_string()
    };
    let enc = r(&["-w", &wrap], data);
    if enc.code != 0 {
        panic!(
            "{APPLET} -w {wrap} on {} bytes exited {}: {}",
            data.len(),
            enc.code,
            String::from_utf8_lossy(&enc.stderr)
        );
    }
    for dec_args in [&["-d"][..], &["-d", "-i"][..]] {
        let dec = r(dec_args, &enc.stdout);
        if dec.code != 0 {
            panic!(
                "{APPLET} {} of {} bytes (wrap {wrap}) exited {}: {}",
                dec_args.join(" "),
                data.len(),
                dec.code,
                String::from_utf8_lossy(&dec.stderr)
            );
        }
        assert_eq!(
            dec.stdout, data,
            "{APPLET} {} of {} bytes (wrap {wrap}) did not round-trip",
            dec_args.join(" "),
            data.len()
        );
    }
});
