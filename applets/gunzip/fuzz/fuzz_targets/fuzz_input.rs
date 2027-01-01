#![no_main]
// G9: broken packed data. The first byte says how: the rest as it is, after a good header (the
// deflate data is then the fuzzer's), or a good file with bytes of it changed.
use libfuzzer_sys::fuzz_target;

const HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
/// `hello\n`, packed.
const HELLO: [u8; 26] = [
    0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xe7, 2, 0, 0x20, 0x30, 0x3a,
    0x36, 6, 0, 0, 0,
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
        1 => &["-l", "-v"],
        _ => &["-f", "-f", "-v"],
    };
    let _ = gvnix_applet_api::testing::run::<applet_gunzip::Gunzip>(args, &input);
});
