#![no_main]
// G9: broken packed data. The first byte says how: the rest as it is, after a good header (the
// blocks are then the fuzzer's), or a good file with bytes of it changed.
use libfuzzer_sys::fuzz_target;

/// The start of a file and of its first block.
const HEADER: [u8; 10] = *b"BZh11AY&SY";
/// `hello\n`, packed.
const HELLO: [u8; 42] = [
    0x42, 0x5a, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0xc1, 0xc0, 0x80, 0xe2, 0x00, 0x00,
    0x01, 0x41, 0x00, 0x00, 0x10, 0x02, 0x44, 0xa0, 0x00, 0x30, 0xcd, 0x00, 0xc3, 0x46, 0x29, 0x97,
    0x17, 0x72, 0x45, 0x38, 0x50, 0x90, 0xc1, 0xc0, 0x80, 0xe2,
];

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let input = match first % 3 {
        0 => rest.to_vec(),
        1 => [&HEADER[..], rest].concat(),
        _ => {
            let mut f = [&HELLO[..], &HELLO[..]].concat();
            for c in rest.chunks_exact(2) {
                let at = usize::from(c[0]) % f.len();
                f[at] ^= c[1];
            }
            f
        }
    };
    let args: &[&str] = match first / 3 % 3 {
        0 => &[],
        1 => &["-s", "-v"],
        _ => &["-f"],
    };
    let _ = gvnix_applet_api::testing::run::<applet_bunzip2::Bunzip2>(args, &input);
});
